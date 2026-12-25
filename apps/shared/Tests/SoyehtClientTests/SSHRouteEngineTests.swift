#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  extension EngineFixture {
    /// A program that stands in for `ssh`: it keeps the arguments it was given and its process id,
    /// and runs the real `soyeht connect` of this fixture's engine, the bridge of contract 22.
    func bridgeProgram() throws -> (ssh: URL, arguments: URL, pid: URL) {
      let paths = (
        ssh: directory.appendingPathComponent("ssh"),
        arguments: directory.appendingPathComponent("ssh-arguments.txt"),
        pid: directory.appendingPathComponent("ssh-pid.txt")
      )
      let soyeht = binaries.appendingPathComponent("soyeht").path
      try """
      #!/bin/sh
      printf '%s\\n' "$@" > '\(paths.arguments.path)'
      echo $$ > '\(paths.pid.path)'
      exec '\(soyeht)' --profile dev --data-dir '\(directory.path)' connect
      """.write(to: paths.ssh, atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes(
        [.posixPermissions: 0o755], ofItemAtPath: paths.ssh.path)
      return paths
    }

    /// The programs, and the wait until the engine answers: the bridge of the test is run without
    /// `--start`, so the engine must be there when it dials.
    func startEngineOnly() async throws {
      try await start()
      try await until { self.logText.contains("engine.ready") }
    }
  }

  @MainActor @Suite struct SSHRouteEngine {
    /// An engine of this computer reached the way a remote one is: `SSHProcessLauncher` starts a
    /// program in place of `ssh` that runs the real `soyeht connect`, the bridge of contract 22.
    @Test func anEngineIsReachedThroughTheBridgeAndAWakeProbesTheLiveRoute() async throws {
      guard let fixture = EngineFixture() else { return }
      let program = try fixture.bridgeProgram()
      let target = try #require(SSHTarget(parsing: "ana@gpu-box:2222"))
      let client = EngineClient(ssh: target, launcher: SSHProcessLauncher(executable: program.ssh))
      defer { fixture.tearDown(client) }
      try await fixture.startEngineOnly()
      client.start()
      try await until { client.connected }

      #expect(client.route == .ssh)
      #expect(client.connectionActor?.role == .human_local)
      let given = try String(contentsOf: program.arguments, encoding: .utf8)
      #expect(given.split(separator: "\n").map(String.init) == target.arguments)

      // A route that answers the probe is left alone. The deadline is far off, so that an answer
      // is what ends this probe, and another request shows that the same line still carries.
      let (revision, wire) = (client.connectionRevision, client.wire)
      client.systemWoke(probe: .seconds(60))
      #expect(client.wake.probing)
      try await until { !client.wake.probing }
      _ = try await client.request(.engineStatus, .object([:]))
      #expect(client.connected && client.connectionRevision == revision && client.wire === wire)

      // One that does not (the bridge is stopped, as a lost network stops it) is ended and dialled.
      let pidText = try String(contentsOf: program.pid, encoding: .utf8)
      let bridge = try #require(pid_t(pidText.trimmingCharacters(in: .whitespacesAndNewlines)))
      kill(bridge, SIGSTOP)
      defer { kill(bridge, SIGCONT) }
      client.systemWoke(probe: .milliseconds(200))
      #expect(client.wake.probing)
      // The program runs again only after the probe has ended: however late that is, nothing can
      // answer it first. The route ends with the probe; the program's end (a signal it cannot take
      // while stopped) is delivered once it runs again.
      try await until { !client.wake.probing }
      kill(bridge, SIGCONT)
      try await until { client.connected && client.connectionRevision > revision }
      #expect(client.connectionRevision > revision)
      // The route's program ends with the client before the engine does.
      client.stop()
    }
  }
#endif
