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
