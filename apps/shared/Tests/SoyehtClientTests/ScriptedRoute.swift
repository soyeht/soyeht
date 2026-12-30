#if os(macOS)
  import Foundation
  import SoyehtProtocol

  @testable import SoyehtClient

  /// A scripted program: what it prints, says on standard error and how it ends; it keeps input.
  final class ScriptedPipe: ProgramPipe, @unchecked Sendable {
    private let lock = NSLock()
    private var chunks: [Data]
    private var ended: Bool
    private var waiting: CheckedContinuation<Data?, Never>?
    private var bytesWritten = Data()
    let standardError: String
    let status: Int32?
    private let helloReply: (@Sendable (JsonValue) -> JsonValue)?

    /// A program that prints `output` and then ends, or, with `ends` false, stays silent after it.
    /// `helloReply` is what it prints when the client says `hello`: at once and off the main
    /// actor, so that a busy machine cannot let the request's own deadline pass first.
    init(
      output: [Data] = [], standardError: String = "", status: Int32? = nil, ends: Bool = true,
      helloReply: (@Sendable (JsonValue) -> JsonValue)? = nil
    ) {
      (chunks, ended, self.standardError, self.status) = (output, ends, standardError, status)
      self.helloReply = helloReply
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

    func write(_ data: Data) async throws {
      lock.withLock { bytesWritten.append(data) }
      guard let helloReply, let message = try Greeting.messages(in: data).first,
        message["method"].string == RequestMethod.hello.rawValue
      else { return }
      push(try Greeting.frame(helloReply(message)))
    }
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
      return try frame(message)
    }

    static func frame(_ message: JsonValue) throws -> Data {
      try Frame(kind: FrameKind.json, payload: JSONEncoder().encode(message)).encode()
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

  /// Whether `loop`, a client's connection loop, ends: nothing of it dials or writes after that,
  /// whatever time passes.
  @MainActor func loopEnds(_ loop: Task<Void, Never>) async -> Bool {
    var ended = false
    Task {
      await loop.value
      ended = true
    }
    return await settles(within: 10000) { ended }
  }

  /// Time a test holds: it passes only when the test says, and `looks` counts the times a waiting
  /// client looked for a wake.
  final class HandClock: @unchecked Sendable {
    private let lock = NSLock()
    private var instant = ContinuousClock.now
    private var slept = 0

    var looks: Int { lock.withLock { slept } }
    func pass(_ duration: Duration) { lock.withLock { instant = instant.advanced(by: duration) } }

    var rest: RestClock {
      RestClock(
        now: { self.lock.withLock { self.instant } },
        sleep: { _ in
          self.lock.withLock { self.slept += 1 }
          try await Task.sleep(for: .milliseconds(2))
        })
    }
  }

  /// `count` dials were made and `condition` holds, and there are still `count` after the waiting
  /// client has looked again.
  @MainActor func onlyDials(
    _ count: Int, _ launcher: ScriptedLauncher, _ clock: HandClock,
    where condition: () -> Bool = { true }
  ) async -> Bool {
    guard await settles(within: 10000, { launcher.launches.count == count && condition() }) else {
      return false
    }
    let seen = clock.looks
    return await settles(within: 10000) { clock.looks >= seen + 3 }
      && launcher.launches.count == count
  }
#endif
