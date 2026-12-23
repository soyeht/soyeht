import Foundation
import Network
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A server on the loopback address that is not the Mac: it greets with the engine's id, which is
/// public, keeps what the device sends, and refuses it.
private final class DialedServer: @unchecked Sendable {
  private let listener: NWListener
  private let queue = DispatchQueue(label: "dialed-server")
  private let lock = NSLock()
  private var read: [JsonValue] = []
  private let greeting: JsonValue

  var requests: [JsonValue] { lock.withLock { read } }

  init(engineId: String) throws {
    greeting = .object([
      "jsonrpc": .string("2.0"), "method": .string("auth.challenge"),
      "params": .object([
        "nonce": .string(Data(count: 32).base64EncodedString()), "engineId": .string(engineId),
      ]),
    ])
    let parameters = NWParameters.tcp
    parameters.requiredInterfaceType = .loopback
    parameters.defaultProtocolStack.applicationProtocols.insert(
      NWProtocolWebSocket.Options(), at: 0)
    listener = try NWListener(using: parameters, on: .any)
  }

  func start() async throws -> UInt16 {
    listener.newConnectionHandler = { [self] connection in
      connection.start(queue: queue)
      send(greeting, on: connection)
      receive(on: connection)
    }
    listener.start(queue: queue)
    for _ in 0..<500 {
      if let port = listener.port?.rawValue, listener.state == .ready { return port }
      try await Task.sleep(for: .milliseconds(10))
    }
    throw ClientFailure.timeout
  }

  func stop() { listener.cancel() }

  private func receive(on connection: NWConnection) {
    connection.receiveMessage { [self] data, _, _, error in
      guard error == nil, let data,
        let request = try? JSONDecoder().decode(JsonValue.self, from: data)
      else { return connection.cancel() }
      lock.withLock { read.append(request) }
      send(
        .object([
          "jsonrpc": .string("2.0"), "id": request["id"],
          "error": .object([
            "code": .integer(-32602), "message": .string("missing field `code`"),
            "data": .object(["kind": .string(ErrorKind.invalid_params.rawValue)]),
          ]),
        ]), on: connection)
      receive(on: connection)
    }
  }

  private func send(_ message: JsonValue, on connection: NWConnection) {
    let context = NWConnection.ContentContext(
      identifier: "text", metadata: [NWProtocolWebSocket.Metadata(opcode: .text)])
    connection.send(
      content: try? JSONEncoder().encode(message), contentContext: context,
      completion: .idempotent)
  }
}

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
