import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let code = String(repeating: "a", count: 43)
private let engine = "00000000-0000-4000-8000-000000000001"
private let linkKey = "0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc"

@MainActor @Test func reachabilityEventsReachTheClientAndThePairingSheet() throws {
  let client = EngineClient(socket: "/tmp/pairing-reachability.sock")
  #expect(client.reachability == nil)
  #expect(client.pairingGuidance.isProblem == false)

  try client.applyReachability(
    .encoded(EngineReachability(remote: false, reason: .tailnet_address_not_found)))
  #expect(client.reachability?.remote == false)
  #expect(
    client.pairingGuidance.text == "Not reachable from your devices: Tailscale address not found")
  #expect(client.pairingGuidance.isProblem)

  try client.applyReachability(.encoded(EngineReachability(remote: true)))
  #expect(client.reachability?.remote == true)
  #expect(client.pairingGuidance.isProblem == false)
}

@Test func everyUnreachableReasonExplainsItselfAndReachableSaysNothing() {
  #expect(EngineReachability(remote: true).problemText == nil)
  let reasons: [EngineReachabilityReason] = [
    .tailnet_address_not_found, .tailnet_lookup_failed, .tailnet_listen_failed,
    .tailnet_port_in_use, .loopback_only,
  ]
  let texts = reasons.compactMap { EngineReachability(remote: false, reason: $0).problemText }
  #expect(texts.count == reasons.count)
  #expect(Set(texts).count == reasons.count)
  #expect(texts.allSatisfy { $0.hasPrefix("Not reachable from your devices: ") })
}

/// The engine looks for the tailnet address again every two seconds (ADR 0078), so the person is not
/// told to restart anything.
@Test func thePortInUseTextSaysSoyehtConnectsByItself() throws {
  let text = try #require(
    EngineReachability(remote: false, reason: .tailnet_port_in_use).problemText)
  #expect(text.contains("connects by itself"))
  #expect(!text.contains("reopen"))
}

@Test func aLoopbackPairingLinkIsNotReachableFromAnotherDevice() throws {
  let loopback = try PairingLink(
    "soyeht-next://pair?engineId=\(engine)&address=127.0.0.1:47321&code=\(code)&engineKey=\(linkKey)"
  )
  #expect(loopback.reachability.remote == false)
  #expect(loopback.reachability.problemText?.contains("Tailscale address not found") == true)
  let tailnet = try PairingLink(
    "soyeht-next://pair?engineId=\(engine)&address=100.64.0.9:47321&code=\(code)&engineKey=\(linkKey)"
  )
  #expect(tailnet.reachability.remote)
  let tailnetV6 = try PairingLink(
    "soyeht-next://pair?engineId=\(engine)&address=[fd7a:115c:a1e0::9]:47321&code=\(code)&engineKey=\(linkKey)"
  )
  #expect(tailnetV6.reachability.remote)
}

@Test func aCorruptVersionedLayoutFallsBackToAutomaticAndIsLoggedOnce() {
  let corrupt: JsonValue = .object(["version": .integer(2), "mode": .string("sideways")])
  let state = PaneLayoutState(workspaceLayout: corrupt)
  #expect(state == PaneLayoutState())
  // The fallback above already reported this exact layout, so a repeat stays quiet.
  #expect(
    ClientDiagnostics.reportOnce(
      "pane_layout_unusable", key: String(describing: corrupt),
      error: PaneLayoutPersistenceError.invalidTree) == false)
  // A new workspace's unversioned layout is the normal automatic case, not a failure.
  let fresh: JsonValue = .object(["panes": .array([])])
  #expect(PaneLayoutState(workspaceLayout: fresh) == PaneLayoutState())
  #expect(
    ClientDiagnostics.reportOnce(
      "pane_layout_unusable", key: String(describing: fresh),
      error: PaneLayoutPersistenceError.invalidTree))
}

@Test func anUnreadablePhoneStateStartsFreshInsteadOfFailing() {
  #expect(PhoneWritingLocalState.decoded(Data("not json".utf8)) == nil)
  #expect(ClientDiagnostics.attempt("test_attempt", key: "k") { 7 } == 7)
  let failed: Int? = ClientDiagnostics.attempt("test_attempt", key: "k") {
    throw PaneLayoutPersistenceError.invalidTree
  }
  #expect(failed == nil)
}

private func pairStartPayload(remote: Bool? = nil) -> JsonValue {
  let uri =
    "soyeht-next://pair?engineId=\(engine)&address=100.64.0.9:47321"
    + "&code=\(code)&engineKey=\(linkKey)"
  var fields: [String: JsonValue] = [
    "code": .string(code), "uri": .string(uri), "expiresAt": .string("2026-11-07T00:10:00Z"),
  ]
  if let remote { fields["reachability"] = .object(["remote": .bool(remote)]) }
  return .object(fields)
}

@MainActor private final class FakeExpiry {
  var waited: Duration?
  private var pending: CheckedContinuation<Bool, Never>?
  private var armed: CheckedContinuation<Void, Never>?

  func wait(_ duration: Duration) async -> Bool {
    waited = duration
    armed?.resume()
    armed = nil
    return await withCheckedContinuation { pending = $0 }
  }

  func waitUntilArmed() async {
    if pending != nil { return }
    await withCheckedContinuation { armed = $0 }
  }

  func finish(_ expired: Bool) {
    pending?.resume(returning: expired)
    pending = nil
  }
}

@MainActor @Test func closingThePairingSheetDropsAnInFlightCodeAndShowsLaterFailures() async {
  let client = EngineClient(socket: "/tmp/pairing-close.sock")
  var reply: CheckedContinuation<JsonValue, any Error>?
  var started: CheckedContinuation<Void, Never>?
  client.requestStub = { method, _ in
    guard method == .devicePairStart else { throw ClientFailure.invalidFrame }
    started?.resume()
    started = nil
    return try await withCheckedThrowingContinuation { reply = $0 }
  }

  let first = client.beginPairing()
  if reply == nil { await withCheckedContinuation { started = $0 } }
  client.clearPairCode()
  reply?.resume(returning: pairStartPayload())
  await first.value

  #expect(client.pairCode == nil)
  #expect(!client.pairCodeExpired)
  #expect(client.problem == nil)

  client.requestStub = { _, _ in throw ClientFailure.remote("unavailable", "No pairing") }
  await client.beginPairing().value
  #expect(client.pairCode == nil)
  #expect(client.pairingSheetCode == .failed)
  #expect(client.pairingStart.notice != nil)
}

@MainActor @Test func aPairingCodeExpiresOnTimeOrDisconnectAndCanBeReplaced() async throws {
  let client = EngineClient(socket: "/tmp/pairing-expiry.sock")
  let expiry = FakeExpiry()
  defer { expiry.finish(false) }
  client.waitForPairingExpiry = { await expiry.wait($0) }
  client.requestStub = { method, _ in
    guard method == .devicePairStart else { throw ClientFailure.invalidFrame }
    return pairStartPayload()
  }

  await client.beginPairing().value
  await expiry.waitUntilArmed()
  #expect(client.pairCode != nil)
  #expect(client.pairingSheetCode == .code)
  #expect(expiry.waited == .seconds(ProtocolLimits.pairingWindowSeconds))

  expiry.finish(true)
  while !client.pairCodeExpired { await Task.yield() }
  #expect(client.pairCode == nil)
  #expect(client.pairingSheetCode == .failed)
  #expect(client.pairingStart.notice?.message == PairingCopy.codeExpired)

  await client.beginPairing().value
  await expiry.waitUntilArmed()
  #expect(client.pairCode != nil && !client.pairCodeExpired)
  client.disconnect()
  expiry.finish(false)
  #expect(client.pairCode == nil && client.pairCodeExpired)
  #expect(client.pairingSheetCode == .failed)
  #expect(client.pairingStart.notice?.message == PairingCopy.codeExpired)
}

@MainActor private func addPairRequest(_ client: EngineClient, id: String = "r1") throws
  -> PairPrompt
{
  let fingerprint = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
  try client.applyDeviceEvent(
    .devicePairRequested,
    .object([
      "eventId": .string("1"), "at": .string("2026-11-07T00:00:00Z"),
      "requestId": .string(id), "deviceName": .string("Phone"),
      "fingerprint": .string(fingerprint),
    ]))
  return try #require(client.pairRequests.first { $0.requestId == id })
}

@MainActor @Test func aPairingRequestBeingDecidedIsHiddenAndReturnsOnFailure() async throws {
  let client = EngineClient(socket: "/tmp/pairing-decide.sock")
  let request = try addPairRequest(client)

  var reply: CheckedContinuation<JsonValue, any Error>?
  var started: CheckedContinuation<Void, Never>?
  var calls = 0
  client.requestStub = { method, _ in
    if method == .devicePairStart { return pairStartPayload() }
    guard method == .devicePairDecide else { throw ClientFailure.invalidFrame }
    calls += 1
    started?.resume()
    started = nil
    return try await withCheckedThrowingContinuation { reply = $0 }
  }

  client.decidePairing(request, approve: true)
  client.decidePairing(request, approve: true)
  #expect(client.pairRequests.isEmpty)
  if reply == nil { await withCheckedContinuation { started = $0 } }
  #expect(calls == 1)

  reply?.resume(throwing: ClientFailure.remote("failed", "Try again"))
  reply = nil
  while !client.decidingPairRequests.isEmpty { await Task.yield() }
  #expect(client.pairRequests.map(\.requestId) == ["r1"])

  client.decidePairing(request, approve: true)
  #expect(client.pairRequests.isEmpty)
  if reply == nil { await withCheckedContinuation { started = $0 } }
  await client.beginPairing().value
  reply?.resume(returning: .object([:]))
  reply = nil
  while !client.decidingPairRequests.isEmpty { await Task.yield() }
  #expect(client.pairRequests.isEmpty)
  #expect(client.pairCode != nil)

  client.closePairingSheet()
  client.disconnect()
  #expect(!client.pairCodeExpired && client.pairingStart.notice == nil)
}

@MainActor @Test func aRemoteReachabilityEventReplacesAnyShownCodeAndIgnoresAClosedSheet()
  async throws
{
  let client = EngineClient(socket: "/tmp/pairing-reachability-refresh.sock")
  client.waitForPairingExpiry = { _ in false }
  var starts = 0
  client.requestStub = { method, _ in
    guard method == .devicePairStart else { throw ClientFailure.invalidFrame }
    starts += 1
    return pairStartPayload(remote: true)
  }

  try client.applyReachability(.encoded(EngineReachability(remote: true)))
  #expect(starts == 0)

  await client.beginPairing().value
  #expect(starts == 1)
  #expect(client.pairCode?.reachability?.remote == true)

  try client.applyReachability(
    .encoded(EngineReachability(remote: false, reason: .tailnet_address_not_found)))
  #expect(starts == 1)

  try client.applyReachability(.encoded(EngineReachability(remote: true)))
  while starts < 2 || client.pairCode == nil { await Task.yield() }
  #expect(starts == 2)
  #expect(client.pairCode != nil)
}

@MainActor @Test func approvingAPairingRequestEndsTheShownCodeInsteadOfWaiting() async throws {
  let client = EngineClient(socket: "/tmp/pairing-approve.sock")
  client.waitForPairingExpiry = { _ in false }
  client.requestStub = { method, _ in
    switch method {
    case .devicePairStart: return pairStartPayload()
    case .devicePairDecide: return .object([:])
    default: throw ClientFailure.invalidFrame
    }
  }

  let early = try addPairRequest(client, id: "r0")
  client.decidePairing(early, approve: true, from: client.pairingFailure)
  while !client.decidingPairRequests.isEmpty { await Task.yield() }
  #expect(!client.pairCodeExpired && client.pairingStart.notice == nil, "no code was shown")

  await client.beginPairing().value
  #expect(client.pairingSheetCode == .code)
  let request = try addPairRequest(client)
  client.decidePairing(request, approve: true, from: client.pairingFailure)
  while !client.decidingPairRequests.isEmpty { await Task.yield() }

  #expect(client.pairCode == nil && client.pairCodeExpired)
  #expect(client.pairingSheetCode == .failed)
  #expect(client.pairingStart.notice?.message == PairingCopy.codeExpired)
}

@MainActor @Test func reachabilityDuringInFlightPairingStartRefreshesAndDropsStaleReply()
  async throws
{
  let client = EngineClient(socket: "/tmp/pairing-inflight-reachability.sock")
  client.waitForPairingExpiry = { _ in false }
  var firstReply: CheckedContinuation<JsonValue, any Error>?
  var firstStarted: CheckedContinuation<Void, Never>?
  var starts = 0
  client.requestStub = { method, _ in
    guard method == .devicePairStart else { throw ClientFailure.invalidFrame }
    starts += 1
    if starts == 1 {
      firstStarted?.resume()
      firstStarted = nil
      return try await withCheckedThrowingContinuation { firstReply = $0 }
    }
    return pairStartPayload(remote: true)
  }

  let first = client.beginPairing()
  if firstReply == nil { await withCheckedContinuation { firstStarted = $0 } }
  try client.applyReachability(.encoded(EngineReachability(remote: true)))
  firstReply?.resume(returning: pairStartPayload(remote: false))
  await first.value
  try await waitUntil { client.pairCode != nil }
  #expect(starts == 2)
  #expect(client.reachability?.remote == true)
  #expect(client.pairCode?.reachability?.remote == true)

  // Closing while a start is in flight clears the flag so later reachability does not restart.
  var secondReply: CheckedContinuation<JsonValue, any Error>?
  var secondStarted: CheckedContinuation<Void, Never>?
  client.requestStub = { method, _ in
    guard method == .devicePairStart else { throw ClientFailure.invalidFrame }
    starts += 1
    secondStarted?.resume()
    secondStarted = nil
    return try await withCheckedThrowingContinuation { secondReply = $0 }
  }
  let closed = client.beginPairing()
  if secondReply == nil { await withCheckedContinuation { secondStarted = $0 } }
  client.closePairingSheet()
  try client.applyReachability(.encoded(EngineReachability(remote: true)))
  #expect(starts == 3)
  secondReply?.resume(returning: pairStartPayload(remote: true))
  await closed.value
}
