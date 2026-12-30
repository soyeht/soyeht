import CryptoKit
import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A server that is not the Mac reads `pair.begin` before the device finds it out. With the link of
/// an engine that takes the window's id the code is not in it, whatever the server answers; the link
/// of an engine from before sends the code, as before.
@Test @MainActor func onlyTheLinkOfAnEngineWithoutWindowIdsSendsTheCodeToTheServerItDials()
  async throws
{
  let vector = try ContractVector.load("engine-proof")
  let asksForId = try #require(vector["pairCode"].string)
  let fromBefore = String(repeating: "A", count: 43)
  let engine = try #require(vector["engineId"].string)
  let engineKey = try #require(vector["engineKeyText"].string)
  for code in [asksForId, fromBefore] {
    let server = try DialedServer(engineId: engine)
    let port = try await server.start()
    defer { server.stop() }
    let link =
      "soyeht-next://pair?engineId=\(engine)&address=127.0.0.1:\(port)&code=\(code)"
      + "&engineKey=\(engineKey)"
    await #expect(throws: ClientFailure.self) {
      _ = try await PairingSession().pair(link, deviceName: "Test phone")
    }
    #expect(server.requests.count == 1)
    let params = try #require(server.requests.first)["params"]
    #expect(params["code"].string == (code == fromBefore ? code : nil))
    #expect(params["codeId"].string == (code == fromBefore ? nil : vector["pairCodeId"].string))
  }
}

private func makeTarget(_ code: String? = nil) async throws -> (DialedServer, String) {
  let key = Curve25519.Signing.PrivateKey()
  let engine = "6f1e2d3c-4b5a-4978-8a6b-5c4d3e2f1a0b"
  let server = try DialedServer(engineId: engine) { request in
    func result(_ value: JsonValue) -> JsonValue {
      .object(["jsonrpc": .string("2.0"), "id": request["id"], "result": value])
    }
    guard request["method"].string == RequestMethod.pairBegin.rawValue else {
      var proved: [String: JsonValue] = ["status": .string("pending")]
      proved["approvalCode"] = code.map(JsonValue.string)
      return [result(.object(proved))]
    }
    let challenge = Data(repeating: 3, count: 32)
    guard
      let device = request["params"]["devicePublicKey"].string.flatMap({ Data(base64Encoded: $0) }),
      let proof = try? key.signature(
        for: Data("soyeht-engine-pair-v1".utf8) + challenge + device + Data("request".utf8))
    else { return [] }
    return [
      result(
        .object([
          "requestId": .string("request"),
          "challenge": .string(challenge.base64EncodedString()),
          "engineProof": .string(proof.base64EncodedString()),
        ]))
    ]
  }
  let port = try await server.start()
  let engineKey = key.publicKey.rawRepresentation.base64EncodedString()
    .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
    .replacingOccurrences(of: "=", with: "")
  let link =
    "soyeht-next://pair?engineId=\(engine)&address=127.0.0.1:\(port)"
    + "&code=\(String(repeating: "A", count: 43))&engineKey=\(engineKey)"
  return (server, link)
}

@MainActor private func waitUntil(_ session: PairingSession, is status: String) async {
  while session.status != status {
    await withCheckedContinuation { resume in
      withObservationTracking {
        _ = session.status
      } onChange: {
        Task { @MainActor in resume.resume() }
      }
    }
  }
}

/// A Linux computer asks the person to type the code only the new device was given (ADR 0164): the
/// device shows it from the answer to `pair.prove` until the pairing ends. A Mac sends none, and
/// what is not six digits is not shown.
@Test(arguments: [("482913", "482 913"), ("48291", nil), (nil, nil)]) @MainActor
func theCodeOfTheComputerIsThereToShowWhileItWaits(code: String?, shown: String?) async throws {
  let (server, link) = try await makeTarget(code)
  defer { server.stop() }
  let session = PairingSession()
  let pairing = Task { try await session.pair(link, deviceName: "Test phone") }
  await waitUntil(session, is: PairingCopy.waitingForTheComputer)
  #expect(session.status == PairingCopy.waitingForTheComputer)
  #expect(server.requests.map(\.["method"].string) == ["pair.begin", "pair.prove"])
  #expect(session.approvalCode == shown)
  pairing.cancel()
  session.cancel()
  await #expect(throws: (any Error).self) { _ = try await pairing.value }
  #expect(session.approvalCode == nil)
}

@MainActor private final class Gate {
  private var pending: CheckedContinuation<Bool, Never>?
  func wait(_ duration: Duration) async -> Bool {
    await withCheckedContinuation { pending = $0 }
  }
  func waitUntilArmed() async {
    while pending == nil { await Task.yield() }
  }
  func finish(_ expired: Bool) {
    pending?.resume(returning: expired)
    pending = nil
  }
}

@Test @MainActor func passingTheDeadlineEndsWithTimeoutAndDoesNotRetry() async throws {
  let (server, link) = try await makeTarget()
  defer { server.stop() }
  var current = Date(timeIntervalSince1970: 1_000)
  let gate = Gate()
  defer { gate.finish(false) }
  let session = PairingSession()
  session.now = { current }
  session.retryDelay = .zero
  session.waitForExpiry = { await gate.wait($0) }

  let pairing = Task { try await session.pair(link, deviceName: "Test phone") }
  await waitUntil(session, is: PairingCopy.waitingForTheComputer)
  await gate.waitUntilArmed()
  current = current.addingTimeInterval(TimeInterval(ProtocolLimits.pairingWindowSeconds))
  gate.finish(true)

  await #expect {
    _ = try await pairing.value
  } throws: { error in
    if case ClientFailure.timeout = error { return true }
    return false
  }
  #expect(server.requests.map(\.["method"].string) == ["pair.begin", "pair.prove"])
}

@Test @MainActor func disconnectingBeforeTheDeadlineRetriesAsBefore() async throws {
  let (server, link) = try await makeTarget()
  defer { server.stop() }
  let session = PairingSession()
  session.now = { Date(timeIntervalSince1970: 1_000) }
  session.retryDelay = .zero
  session.waitForExpiry = { _ in false }

  let pairing = Task { try await session.pair(link, deviceName: "Test phone") }
  for attempt in 0..<5 {
    await waitUntil(session, is: PairingCopy.waitingForTheComputer)
    session.cancel()
    if attempt < 4 { await waitUntil(session, is: PairingCopy.reconnecting) }
  }
  await #expect {
    _ = try await pairing.value
  } throws: { error in
    if case ClientFailure.timeout = error { return false }
    return true
  }
  #expect(server.requests.filter { $0["method"].string == "pair.begin" }.count == 5)
}

@Test func theDigitsOfTheComputerAreShownAsTheSharedVectorSays() throws {
  let cases = try #require(ContractVector.load("pairing-approval")["cases"].array)
  #expect(cases.count >= 10)
  for sample in cases {
    let input = try #require(sample["input"].string)
    #expect(PairingCopy.approvalCode(input) == sample["grouped"].string, "\(input)")
  }
}
