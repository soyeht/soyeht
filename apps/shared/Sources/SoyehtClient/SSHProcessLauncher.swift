#if os(macOS)
  import Foundation
  import SoyehtProtocol

  /// Starts the system's `ssh` for the route of contract 22, section 4. This file is the only place
  /// the shared client starts a program for a route, and it exists on macOS alone: the iPhone and
  /// iPad build holds no code that could (`NoProgramStartTests`).
  public struct SSHProcessLauncher: ProgramLauncher {
    /// The `ssh` of macOS, always: never one found on a search path.
    public static let system = URL(fileURLWithPath: "/usr/bin/ssh")
    private let executable: URL

    /// A test starts a program of its own in place of `ssh`.
    public init(executable: URL = SSHProcessLauncher.system) { self.executable = executable }

    public func launch(arguments: [String]) throws -> any ProgramPipe {
      try ProcessPipe(executable: executable, arguments: arguments)
    }
  }

  /// A program whose standard input and output are the route.
  final class ProcessPipe: ProgramPipe, @unchecked Sendable {
    private let process = Process()
    private let input = Pipe()
    private let output = Pipe()
    private let errors = Pipe()
    private let lock = NSLock()
    private var kept = Data()
    private let errorsEnded = DispatchSemaphore(value: 0)
    private var ended = false
    private var exitStatus: Int32?
    private var waiters: [CheckedContinuation<Int32?, Never>] = []

    init(executable: URL, arguments: [String]) throws {
      process.executableURL = executable
      process.arguments = arguments
      process.standardInput = input
      process.standardOutput = output
      process.standardError = errors
      // A write to a program that has gone is an error to report, not a signal that ends the app.
      _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
      process.terminationHandler = { [self] exited in
        let code: Int32? = exited.terminationReason == .exit ? exited.terminationStatus : nil
        let waiting = lock.withLock {
          (ended, exitStatus) = (true, code)
          defer { waiters = [] }
          return waiters
        }
        for waiter in waiting { waiter.resume(returning: code) }
      }
      try process.run()
      let errors = errors.fileHandleForReading
      Thread.detachNewThread { [self] in
        // The whole life of the program, so that one with much to say never stops on a full pipe.
        // `availableData` returns what a read finds, and nothing at the end: `read(upToCount:)`
        // waits for the whole count or the end, which would hold every frame back.
        while case let chunk = errors.availableData, !chunk.isEmpty {
          lock.withLock {
            let room = ClientPolicy.capsBridgeStderrBytes - kept.count
            if room > 0 { kept.append(chunk.prefix(room)) }
          }
        }
        errorsEnded.signal()
      }
    }

    var standardError: String { lock.withLock { String(decoding: kept, as: UTF8.self) } }

    func read() async throws -> Data? {
      let handle = output.fileHandleForReading
      return try await withCheckedThrowingContinuation { continuation in
        DispatchQueue.global().async {
          // `availableData` returns what a read finds, and nothing at the end of the output.
          let chunk = handle.availableData
          continuation.resume(returning: chunk.isEmpty ? nil : chunk)
        }
      }
    }

    func write(_ data: Data) async throws {
      let handle = input.fileHandleForWriting
      try await withCheckedThrowingContinuation {
        (continuation: CheckedContinuation<Void, Error>) in
        DispatchQueue.global().async {
          do {
            try handle.write(contentsOf: data)
            continuation.resume()
          } catch { continuation.resume(throwing: error) }
        }
      }
    }

    func finished() async -> Int32? {
      let code = await withCheckedContinuation {
        (continuation: CheckedContinuation<Int32?, Never>) in
        let done = lock.withLock { () -> (Bool, Int32?) in
          if !ended { waiters.append(continuation) }
          return (ended, exitStatus)
        }
        if done.0 { continuation.resume(returning: done.1) }
      }
      // What it said before it ended is read before the reason is decided.
      await withCheckedContinuation { continuation in
        DispatchQueue.global().async {
          if self.errorsEnded.wait(timeout: .now() + 1) == .success { self.errorsEnded.signal() }
          continuation.resume()
        }
      }
      return code
    }

    func terminate() {
      if process.isRunning { process.terminate() }
      do { try input.fileHandleForWriting.close() } catch {
        // Already closed: the program has ended.
      }
    }
  }
#endif
