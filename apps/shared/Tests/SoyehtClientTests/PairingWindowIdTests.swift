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

/// A Linux computer asks the person to type the code only the new device was given (ADR 0164): the
/// device shows it from the answer to `pair.prove` until the pairing ends. A Mac sends none, and
/// what is not six digits is not shown.
@Test(arguments: [("482913", "482 913"), ("48291", nil), (nil, nil)]) @MainActor
func theCodeOfTheComputerIsThereToShowWhileItWaits(code: String?, shown: String?) async throws {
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
  defer { server.stop() }
  let engineKey = key.publicKey.rawRepresentation.base64EncodedString()
    .replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
    .replacingOccurrences(of: "=", with: "")
  let session = PairingSession()
  let link =
    "soyeht-next://pair?engineId=\(engine)&address=127.0.0.1:\(port)"
    + "&code=\(String(repeating: "A", count: 43))&engineKey=\(engineKey)"
  let pairing = Task { try await session.pair(link, deviceName: "Test phone") }
  for _ in 0..<1_000 where session.status != PairingCopy.waitingForTheComputer {
    try await Task.sleep(for: .milliseconds(10))
  }
  #expect(session.status == PairingCopy.waitingForTheComputer)
  #expect(server.requests.map(\.["method"].string) == ["pair.begin", "pair.prove"])
  #expect(session.approvalCode == shown)
  pairing.cancel()
  session.cancel()
  await #expect(throws: (any Error).self) { _ = try await pairing.value }
  #expect(session.approvalCode == nil)
}

@Test func theDigitsOfTheComputerAreShownAsTheSharedVectorSays() throws {
  let cases = try #require(ContractVector.load("pairing-approval")["cases"].array)
  #expect(cases.count >= 10)
  for sample in cases {
    let input = try #require(sample["input"].string)
    #expect(PairingCopy.approvalCode(input) == sample["grouped"].string, "\(input)")
  }
}
