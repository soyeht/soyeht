#if os(macOS)
  import Darwin
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The first slice of a busy main actor, and the one it stays at unless it is asked to grow.
  private let firstBusySlice = 0.05

  /// The main actor held, with no turn for anything else, for `seconds`.
  @MainActor func holdMainActor(_ seconds: Double) { Thread.sleep(forTimeInterval: seconds) }

  /// The main actor kept busy, the way a window of many panes keeps it: work in slices of 50 ms
  /// with the other main-actor jobs between them, so each hop a connection takes through the main
  /// actor costs a slice. (A hold with no turns at all would also stop every other test of the
  /// suite, which share the main actor.) It lasts at least `seconds` and until `condition` holds,
  /// and never more than `cap` seconds; a test asserts on `condition`, not on the time.
  ///
  /// A test whose condition is a backlog of what the engine sends (a stall long enough for more
  /// than a limit to arrive) passes `longestSlice`: the slices double up to it, so the stall
  /// outlasts however slowly a loaded host makes the engine send, and no rate is assumed.
  @MainActor func keepMainActorBusy(
    for seconds: Double = 0, until condition: () -> Bool = { true }, cap: Double = 30,
    longestSlice: Double = firstBusySlice
  ) async {
    let now = { DispatchTime.now().uptimeNanoseconds }
    let (least, most) = (now() + UInt64(seconds * 1e9), now() + UInt64(cap * 1e9))
    var slice = firstBusySlice
    while now() < most, now() < least || !condition() {
      holdMainActor(slice)
      slice = min(slice * 2, longestSlice)
      try? await Task.sleep(for: .milliseconds(20))
    }
  }

  /// An engine that speaks only the frames: it greets, records every request it reads with the
  /// time it read it, answers each through `answer`, and sends whatever a test pushes. It runs on
  /// a thread of its own, so a test that blocks the main actor does not block it.
  ///
  /// That thread alone closes the connection, as it leaves. A descriptor closed under a thread that
  /// is still going to read it is a number the next socket of the process takes: the thread of a
  /// stopped server then reads what another test was sent, and that test waits for an answer which
  /// never comes.
  final class FakeEngineServer: @unchecked Sendable {
    struct Request: Sendable {
      let id: String
      let method: String
      let params: JsonValue
      /// `DispatchTime` uptime, the clock of the test's own readings.
      let arrivedNs: UInt64
    }

    /// The answer's `result`, or `nil` to leave the request unanswered.
    typealias Answer = @Sendable (Request) -> JsonValue?

    let path = "/tmp/sn-fe-\(UUID().uuidString.prefix(8)).sock"
    private let listener: Int32
    private let lock = NSLock()
    /// Held for a whole write, and to close the connection: nothing is written to a closed one.
    private let writing = NSLock()
    private var connection: Int32 = -1
    private var stopped = false
    private var released = false
    private var received: [Request] = []
    private var answer: Answer
    /// Entered while the server's thread lives.
    private let thread = DispatchGroup()

    init(answer: @escaping Answer = { _ in .object([:]) }) throws {
      self.answer = answer
      // A write to a client that has gone is an error to ignore, not a signal that ends the run.
      signal(SIGPIPE, SIG_IGN)
      listener = socket(AF_UNIX, SOCK_STREAM, 0)
      guard Self.withAddress(path, { bind(listener, $0, $1) }) == 0, listen(listener, 1) == 0
      else {
        close(listener)
        throw ClientFailure.disconnected
      }
      thread.enter()
      Thread.detachNewThread { [self] in
        serve()
        thread.leave()
      }
    }

    private static func withAddress(
      _ path: String, _ body: (UnsafePointer<sockaddr>, socklen_t) -> Int32
    ) -> Int32 {
      var address = sockaddr_un()
      address.sun_family = sa_family_t(AF_UNIX)
      withUnsafeMutableBytes(of: &address.sun_path) { buffer in
        _ = path.withCString {
          strlcpy(buffer.baseAddress!.assumingMemoryBound(to: CChar.self), $0, buffer.count)
        }
      }
      return withUnsafePointer(to: &address) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
          body($0, socklen_t(MemoryLayout<sockaddr_un>.size))
        }
      }
    }

    var requests: [Request] { lock.withLock { received } }

    func setAnswer(_ answer: @escaping Answer) { lock.withLock { self.answer = answer } }

    /// Frames, sent to the client in this order and in as many writes as `slices` says.
    func push(_ frames: [Frame], slices: Int = 1) throws {
      var bytes = Data()
      for frame in frames { bytes.append(try frame.encode()) }
      let step = max(1, (bytes.count + slices - 1) / slices)
      var offset = 0
      while offset < bytes.count {
        write(bytes.subdata(in: offset..<min(offset + step, bytes.count)))
        offset += step
      }
    }

    func push(json values: [JsonValue]) throws {
      try push(
        try values.map { Frame(kind: FrameKind.json, payload: try JSONEncoder().encode($0)) })
    }

    /// A wire to this engine with its greeting read. The greeting deadline runs from `open`, and
    /// the suites that use this run on the main actor, which on a loaded host the other tests keep
    /// for minutes between `open` and the read of the greeting: a deadline of a minute closed the
    /// wire behind a test that had not had its turn yet, and its next read said `.disconnected`.
    /// What a deadline does is `WireTimeoutTests`'s business, so none can fire here.
    @MainActor func openedWire() async throws -> Wire {
      let wire = Wire(socket: path)
      do {
        try await wire.open(greetingTimeout: .seconds(86_400))
        _ = try await wire.next()
      } catch {
        wire.close()
        throw error
      }
      return wire
    }

    /// Ends the server and returns once its thread has left, so that nothing of it can touch a
    /// descriptor of the process again. A thread that does not leave fails the test, and keeps its
    /// descriptors: closing them under it is the fault this waits to avoid. A later stop tries again.
    ///
    /// It holds its caller, mostly the main actor every test shares, so its bound is short: the
    /// thread leaves at once unless an `answer` holds it.
    func stop(
      within quiet: Duration = .seconds(10), sourceLocation: SourceLocation = #_sourceLocation
    ) {
      lock.withLock {
        stopped = true
        // The thread closes the connection under this lock, so the number is still its own.
        if connection >= 0 { shutdown(connection, SHUT_RDWR) }
      }
      wakeAccept()
      let limit = TestDeadline.loadScaled(quiet)
      guard thread.wait(timeout: .now() + limit / .seconds(1)) == .success else {
        Issue.record(
          "The fake engine's thread had not left \(limit) after stop()",
          sourceLocation: sourceLocation)
        return
      }
      // One stop alone closes the listener: closed twice, the number is another socket's by then.
      let closes = lock.withLock {
        defer { released = true }
        return !released
      }
      guard closes else { return }
      close(listener)
      unlink(path)
    }

    /// A thread still waiting for a client gets one, and finds the server stopped. With no such
    /// thread this reaches nobody, and a listener whose backlog is full refuses it at once.
    private func wakeAccept() {
      let client = socket(AF_UNIX, SOCK_STREAM, 0)
      guard client >= 0 else { return }
      _ = Self.withAddress(path) { connect(client, $0, $1) }
      close(client)
    }

    private func write(_ data: Data) {
      writing.withLock {
        let fd = lock.withLock { connection }
        guard fd >= 0 else { return }
        data.withUnsafeBytes { buffer in
          var sent = 0
          while sent < buffer.count {
            let count = Darwin.write(fd, buffer.baseAddress! + sent, buffer.count - sent)
            if count <= 0 { return }
            sent += count
          }
        }
      }
    }

    /// Takes one client, serves it until it goes or the server stops, and closes its connection.
    private func serve() {
      let fd = accept(listener, nil, nil)
      guard fd >= 0 else { return }
      let serves = lock.withLock {
        if !stopped { connection = fd }
        return !stopped
      }
      if serves { serve(fd) }
      writing.withLock {
        lock.withLock {
          connection = -1
          close(fd)
        }
      }
    }

    private func serve(_ fd: Int32) {
      try? push(json: [.object(["jsonrpc": .string("2.0"), "method": .string("auth.challenge")])])
      while let header = read(fd, count: 5) {
        let size = header.dropFirst().reduce(0) { ($0 << 8) | Int($1) }
        guard let body = read(fd, count: size),
          let frame = try? Frame.decode(header + body)
        else { return }
        guard frame.kind == FrameKind.json,
          let message = try? JSONDecoder().decode(JsonValue.self, from: frame.payload),
          let id = message["id"].string, let method = message["method"].string
        else { continue }
        let request = Request(
          id: id, method: method, params: message["params"],
          arrivedNs: DispatchTime.now().uptimeNanoseconds)
        let respond = lock.withLock {
          received.append(request)
          return answer
        }
        guard let result = respond(request) else { continue }
        try? push(json: [
          .object(["jsonrpc": .string("2.0"), "id": .string(id), "result": result])
        ])
      }
    }

    private func read(_ fd: Int32, count: Int) -> Data? {
      var data = Data(count: count)
      var done = 0
      while done < count {
        let n = data.withUnsafeMutableBytes {
          Darwin.read(fd, $0.baseAddress! + done, count - done)
        }
        if n <= 0 { return nil }
        done += n
      }
      return data
    }
  }
#endif
