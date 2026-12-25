import Foundation
import Network
import SoyehtProtocol

@testable import SoyehtClient

/// A server on the loopback address that is not the Mac: it greets with the engine's id, which is
/// public, keeps what the device sends, and answers each request with `refusal`, or ends the
/// connection when it has none.
final class DialedServer: @unchecked Sendable {
  struct Refusal: Sendable {
    let kind: ErrorKind
    let message: String
    static let missingCode = Refusal(kind: .invalid_params, message: "missing field `code`")
  }

  private let listener: NWListener
  private let queue = DispatchQueue(label: "dialed-server")
  private let lock = NSLock()
  private var read: [JsonValue] = []
  private let greeting: JsonValue
  private let refusal: Refusal?

  var requests: [JsonValue] { lock.withLock { read } }

  init(engineId: String, refusal: Refusal? = .missingCode) throws {
    self.refusal = refusal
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
      guard let refusal else { return connection.cancel() }
      send(
        .object([
          "jsonrpc": .string("2.0"), "id": request["id"],
          "error": .object([
            "code": .integer(-32602), "message": .string(refusal.message),
            "data": .object(["kind": .string(refusal.kind.rawValue)]),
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
