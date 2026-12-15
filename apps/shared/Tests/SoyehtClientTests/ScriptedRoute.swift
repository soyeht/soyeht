#if os(macOS)
  import Foundation
  import SoyehtProtocol

  @testable import SoyehtClient

  /// A program a test scripts: what it prints, what it says on standard error and how it ends. It
  /// keeps every byte the client wrote to it.
  final class ScriptedPipe: ProgramPipe, @unchecked Sendable {
    private let lock = NSLock()
    private var chunks: [Data]
    private var ended: Bool
    private var waiting: CheckedContinuation<Data?, Never>?
    private var bytesWritten = Data()
    let standardError: String
    let status: Int32?

    /// A program that prints `output` and then ends, or, with `ends` false, stays silent after it.
    init(output: [Data] = [], standardError: String = "", status: Int32? = nil, ends: Bool = true) {
      (chunks, ended, self.standardError, self.status) = (output, ends, standardError, status)
    }

    var written: Data { lock.withLock { bytesWritten } }

    func push(_ data: Data) {
      let waiter = lock.withLock { () -> CheckedContinuation<Data?, Never>? in
        defer { waiting = nil }
        if waiting == nil { chunks.append(data) }
        return waiting
      }
      waiter?.resume(returning: data)
    }

    func read() async -> Data? {
      await withCheckedContinuation { continuation in
        let next = lock.withLock { () -> Data?? in
          if !chunks.isEmpty { return .some(chunks.removeFirst()) }
          if ended { return .some(nil) }
          waiting = continuation
          return nil
        }
        if let next { continuation.resume(returning: next) }
      }
    }

    func write(_ data: Data) async throws { lock.withLock { bytesWritten.append(data) } }
    func finished() async -> Int32? { status }
    /// How many times the client ended this program.
    var terminations: Int { lock.withLock { terminateCalls } }
    private var terminateCalls = 0
    func terminate() {
      lock.withLock { terminateCalls += 1 }
      let waiter = lock.withLock { () -> CheckedContinuation<Data?, Never>? in
        ended = true
        defer { waiting = nil }
        return waiting
      }
      waiter?.resume(returning: nil)
    }
  }

  /// A launcher whose programs a test scripts, one for each launch; the last repeats.
  final class ScriptedLauncher: ProgramLauncher, @unchecked Sendable {
    private let lock = NSLock()
    private var scripts: [@Sendable () throws -> any ProgramPipe]
    private var started: [[String]] = []

    init(_ scripts: [@Sendable () throws -> any ProgramPipe]) { self.scripts = scripts }

    var launches: [[String]] { lock.withLock { started } }

    func launch(arguments: [String]) throws -> any ProgramPipe {
      let script = lock.withLock {
        started.append(arguments)
        return scripts.count > 1 ? scripts.removeFirst() : scripts[0]
      }
      return try script()
    }
  }

  enum Greeting {
    static let line = Data("\nsoyeht-connect 1\n".utf8)

    /// The engine's first frame, as `soyeht connect` carries it.
    static func challenge(engineId: String) throws -> Data {
      let message = JsonValue.object([
        "jsonrpc": .string("2.0"), "method": .string(EventName.authChallenge.rawValue),
        "params": .object([
          "nonce": .string(Data(count: 32).base64EncodedString()), "engineId": .string(engineId),
        ]),
      ])
      return try Frame(kind: FrameKind.json, payload: JSONEncoder().encode(message)).encode()
    }

    /// The messages a client wrote to a program, in order.
    static func messages(in bytes: Data) throws -> [JsonValue] {
      var (messages, offset) = ([JsonValue](), 0)
      while bytes.count - offset >= 5 {
        let size = (1...4).reduce(0) { ($0 << 8) | Int(bytes[offset + $1]) }
        let frame = try Frame.decode(bytes.subdata(in: offset..<(offset + 5 + size)))
        messages.append(try JSONDecoder().decode(JsonValue.self, from: frame.payload))
        offset += 5 + size
      }
      return messages
    }
  }

  /// Waits up to `milliseconds` for `condition`; whether it held.
  @MainActor func settles(within milliseconds: Int, _ condition: () -> Bool) async -> Bool {
    for _ in 0..<(milliseconds / 10) {
      if condition() { return true }
      do { try await Task.sleep(for: .milliseconds(10)) } catch { return condition() }
    }
    return condition()
  }
#endif
