import Foundation
import Network
import SoyehtVoice
import Testing

@testable import SoyehtClient

/// A speech provider on this computer's loopback address, answering the two audio endpoints, so
/// the real transport (and its rule of never following a redirect) is exercised end to end.
private final class LoopbackProvider: @unchecked Sendable {
  struct Seen: Equatable {
    let path: String
    let authorization: String?
  }

  private let listener: NWListener
  private let queue = DispatchQueue(label: "loopback-provider")
  private let lock = NSLock()
  private var recorded: [Seen] = []

  var seen: [Seen] { lock.withLock { recorded } }
  private(set) var port: UInt16 = 0

  init() throws {
    let parameters = NWParameters.tcp
    parameters.requiredInterfaceType = .loopback
    listener = try NWListener(using: parameters, on: .any)
  }

  func start() async throws {
    listener.newConnectionHandler = { [self] connection in serve(connection) }
    listener.start(queue: queue)
    for _ in 0..<500 {
      if let assigned = listener.port?.rawValue, listener.state == .ready {
        port = assigned
        return
      }
      try await Task.sleep(for: .milliseconds(10))
    }
    throw CloudSpeechError.timedOut
  }

  func stop() { listener.cancel() }

  private func serve(_ connection: NWConnection) {
    connection.start(queue: queue)
    var buffer = Data()
    func receive() {
      connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { data, _, done, _ in
        buffer.append(data ?? Data())
        if let request = Self.complete(buffer) {
          connection.send(
            content: self.answer(to: request), completion: .contentProcessed { _ in
              connection.cancel()
            })
        } else if done {
          connection.cancel()
        } else {
          receive()
        }
      }
    }
    receive()
  }

  /// The head of a request once its whole body has arrived.
  private static func complete(_ data: Data) -> String? {
    guard let end = data.range(of: Data("\r\n\r\n".utf8)) else { return nil }
    let head = String(decoding: data[..<end.lowerBound], as: UTF8.self)
    let length =
      head.split(separator: "\r\n")
      .compactMap { line -> Int? in
        let parts = line.split(separator: ":", maxSplits: 1)
        guard parts.count == 2, parts[0].lowercased() == "content-length" else { return nil }
        return Int(parts[1].trimmingCharacters(in: .whitespaces))
      }.first ?? 0
    return data.count - end.upperBound >= length ? head : nil
  }

  private func answer(to head: String) -> Data {
    let lines = head.split(separator: "\r\n").map(String.init)
    let path = lines.first?.split(separator: " ").dropFirst().first.map(String.init) ?? ""
    let authorization = lines.first { $0.lowercased().hasPrefix("authorization:") }
      .map { String($0.dropFirst("authorization:".count)).trimmingCharacters(in: .whitespaces) }
    lock.withLock { recorded.append(Seen(path: path, authorization: authorization)) }
    if path.hasPrefix("/moved/") {
      return Self.response("302 Found", headers: ["Location: \(path.dropFirst("/moved".count))"])
    }
    if path.hasSuffix("/audio/speech") {
      let wave = WaveAudio.encode([0.1, 0.2, 0.1], sampleRate: 16_000)
      return Self.response("200 OK", headers: ["Content-Type: audio/wav"], body: wave)
    }
    return Self.response(
      "200 OK", headers: ["Content-Type: application/json"], body: Data(#"{"text":"heard"}"#.utf8))
  }

  private static func response(_ status: String, headers: [String], body: Data = Data()) -> Data {
    let head = (["HTTP/1.1 \(status)"] + headers + ["Content-Length: \(body.count)", "Connection: close"])
      .joined(separator: "\r\n")
    return Data((head + "\r\n\r\n").utf8) + body
  }
}

@MainActor private func provider(base: String) -> (CloudSpeechStore, MemoryProviderKeyVault) {
  let vault = MemoryProviderKeyVault()
  let defaults = UserDefaults(suiteName: "loopback-\(UUID().uuidString)") ?? .standard
  return (CloudSpeechStore(defaults: defaults, vault: vault), vault)
}

private func form(port: UInt16, path: String) -> CloudSpeechForm {
  var form = CloudSpeechForm()
  form.name = "Loopback"
  form.address = "http://127.0.0.1:\(port)\(path)"
  form.hearingModel = "listen-1"
  form.speechModel = "speak-1"
  form.voices = "river"
  form.key = "sk-loopback-0123456789"
  return form
}

@MainActor @Test func theTestReachesAServerOnThisComputerOverTheRealTransportWithTheKey() async throws
{
  let server = try LoopbackProvider()
  try await server.start()
  defer { server.stop() }
  let (store, _) = provider(base: "")
  let id = try #require(store.add(form(port: server.port, path: "/v1")))

  await store.check(id)

  guard case .finished(let lines) = store.checks[id] else {
    Issue.record("no result")
    return
  }
  #expect(lines == [
    CloudSpeechCheckLine(what: "Hearing", problem: nil),
    CloudSpeechCheckLine(what: "Voice", problem: nil),
  ])
  #expect(server.seen.map(\.path) == ["/v1/audio/transcriptions", "/v1/audio/speech"])
  #expect(server.seen.allSatisfy { $0.authorization == "Bearer sk-loopback-0123456789" })
}

@MainActor @Test func aProviderThatRedirectsIsNeverFollowed() async throws {
  let server = try LoopbackProvider()
  try await server.start()
  defer { server.stop() }
  let (store, _) = provider(base: "")
  let id = try #require(store.add(form(port: server.port, path: "/moved/v1")))

  await store.check(id)

  guard case .finished(let lines) = store.checks[id] else {
    Issue.record("no result")
    return
  }
  #expect(lines.map(\.problem) == Array(repeating: CloudSpeechError.redirected.localizedDescription, count: 2))
  #expect(server.seen.map(\.path) == ["/moved/v1/audio/transcriptions", "/moved/v1/audio/speech"])
}
