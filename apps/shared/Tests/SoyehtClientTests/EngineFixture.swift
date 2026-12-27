#if os(macOS)
  import Foundation
  import Testing
  @testable import SoyehtClient

  /// The supervisor and the engine of a disposable data directory, started the way the programs
  /// of a build start; never the installed Dev socket. Both Swift integration tests use it.
  @MainActor final class EngineFixture {
    let directory: URL
    let binaries: URL
    let log: URL
    private let output: FileHandle
    private var supervisor: Process?
    var engine: Process?
    /// The engine program to start, and what it is told through the environment: the test engine and
    /// a hook, for a test that needs the engine to misbehave or to stand in for something.
    var engineProgram = "soyeht-engine"
    var engineEnvironment: [String: String] = [:]

    var socketPath: String { directory.appendingPathComponent("engine.sock").path }
    /// Everything the programs wrote to their standard output and error: the engine's log lines.
    var logText: String { (try? String(contentsOf: log, encoding: .utf8)) ?? "" }

    /// `nil`, with an issue recorded, when the Rust workspace was not built.
    init?() {
      let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent()
      binaries =
        ProcessInfo.processInfo.environment["SOYEHT_TEST_BIN_DIR"]
        .map { URL(fileURLWithPath: $0) } ?? root.appendingPathComponent("engine/target/debug")
      guard
        FileManager.default.isExecutableFile(
          atPath: binaries.appendingPathComponent("soyeht-engine").path)
      else {
        Issue.record("Build the Rust workspace before the native client integration test.")
        return nil
      }
      // "next" is in the name: the bridge refuses a data directory without it (ADR 0112).
      directory = URL(fileURLWithPath: "/tmp/sn-next-sw-" + UUID().uuidString.prefix(8))
      log = directory.appendingPathComponent("test.log")
      do {
        try FileManager.default.createDirectory(
          at: directory, withIntermediateDirectories: true,
          attributes: [.posixPermissions: 0o700])
        try "PROMPT='SWIFT_READY> '\nHISTFILE=\nSAVEHIST=0\n".write(
          to: directory.appendingPathComponent(".zshrc"), atomically: true, encoding: .utf8)
        FileManager.default.createFile(atPath: log.path, contents: nil)
        output = try FileHandle(forWritingTo: log)
      } catch {
        Issue.record("Fixture directory: \(error)")
        return nil
      }
    }

    func launch(_ name: String) throws -> Process {
      let process = Process()
      process.executableURL = binaries.appendingPathComponent(name)
      process.arguments = ["--data-dir", directory.path]
      if name == "soyeht-engine" || name == "soyeht-engine-test" {
        process.arguments! += ["--listen", "127.0.0.1:0"]
      }
      process.environment = try fixtureProcessEnvironment(data: directory)
      if name == engineProgram { process.environment?.merge(engineEnvironment) { _, new in new } }
      process.standardOutput = output
      process.standardError = output
      try process.run()
      return process
    }

    /// The supervisor first, then the engine once the supervisor's socket exists.
    func start() async throws {
      supervisor = try launch("soyeht-ptyd")
      try await until {
        FileManager.default.fileExists(
          atPath: self.directory.appendingPathComponent("ptyd.sock").path)
      }
      engine = try launch(engineProgram)
    }

    /// Starts the programs and the client, and waits for the client to be connected; a refusal says
    /// what the client was told and what the engine wrote.
    func startAndConnect(_ client: EngineClient) async throws {
      try await start()
      client.start()
      do { try await until { client.connected } } catch {
        Issue.record("Client connection: \(client.connectionText) \(logText.suffix(600))")
        throw error
      }
    }

    /// Closes the clients' panes with the command line, stops the clients and the programs, and
    /// removes the directory.
    func tearDown(_ clients: EngineClient...) {
      if engine?.isRunning == true {
        for pane in clients.flatMap(\.panes) {
          let close = Process()
          close.executableURL = binaries.appendingPathComponent("soyeht")
          close.arguments = [
            "--profile", "dev", "--data-dir", directory.path, "pane", "close", pane.paneId,
          ]
          close.standardOutput = output
          close.standardError = output
          if (try? close.run()) != nil { close.waitUntilExit() }
        }
      }
      for client in clients { client.stop() }
      engine?.terminate()
      supervisor?.terminate()
      try? output.close()
      // The supervisor only owns this fixture's children. Normal close is tested elsewhere.
      if engine?.isRunning == true { engine?.waitUntilExit() }
      if supervisor?.isRunning == true { supervisor?.waitUntilExit() }
      try? FileManager.default.removeItem(at: directory)
    }
  }

  /// The environment a fixture's programs start with: the test process's own, with the shell's
  /// configuration in `data` and a home of the fixture's own, an empty 0700 directory inside `data`
  /// that goes with it. The engine reads the home's person's subscription usage (credential files,
  /// keychain, browser cookies) when it starts, which macOS privacy reports as the engine asking
  /// for other apps' data (`scripts/tcc_guard.py`).
  func fixtureProcessEnvironment(data: URL) throws -> [String: String] {
    let home = data.appendingPathComponent("home")
    try FileManager.default.createDirectory(
      at: home, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    var environment = ProcessInfo.processInfo.environment
    environment["HOME"] = home.path
    environment["ZDOTDIR"] = data.path
    return environment
  }

  /// Waits for `condition` for up to `seconds` grown with the host load; a deadline, never an
  /// assertion. What never came names the line that waited for it.
  @MainActor func until(
    seconds: Int = 60, sourceLocation: SourceLocation = #_sourceLocation,
    _ condition: @MainActor () -> Bool
  ) async throws {
    guard await settle(within: .seconds(seconds), until: condition) else {
      Issue.record("it never came", sourceLocation: sourceLocation)
      throw ClientFailure.timeout
    }
  }
#endif
