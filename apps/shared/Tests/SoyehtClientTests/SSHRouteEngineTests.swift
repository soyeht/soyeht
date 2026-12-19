#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  @MainActor @Suite struct SSHRouteEngine {
    /// An engine of this computer reached the way a remote one is: `SSHProcessLauncher` starts a
    /// program in place of `ssh` that runs the real `soyeht connect`, the bridge of contract 22.
    @Test func anEngineIsReachedThroughTheBridgeAndAWakeProbesTheLiveRoute() async throws {
      guard let fixture = EngineFixture() else { return }
      let arguments = fixture.directory.appendingPathComponent("ssh-arguments.txt")
      let ssh = fixture.directory.appendingPathComponent("ssh")
      let pidFile = fixture.directory.appendingPathComponent("ssh-pid.txt")
      let soyeht = fixture.binaries.appendingPathComponent("soyeht").path
      try """
      #!/bin/sh
      printf '%s\\n' "$@" > '\(arguments.path)'
      echo $$ > '\(pidFile.path)'
      exec '\(soyeht)' --profile dev --data-dir '\(fixture.directory.path)' connect
      """.write(to: ssh, atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: ssh.path)
      let target = try #require(SSHTarget(parsing: "ana@gpu-box:2222"))
      let client = EngineClient(ssh: target, launcher: SSHProcessLauncher(executable: ssh))
      defer { fixture.tearDown(client) }
      // The bridge here is run without `--start`, so the engine must answer when it dials.
      try await fixture.start()
      try await until { fixture.logText.contains("engine.ready") }
      client.start()
      try await until { client.connected }

      #expect(client.route == .ssh)
      #expect(client.connectionActor?.role == .human_local)
      let given = try String(contentsOf: arguments, encoding: .utf8)
      #expect(given.split(separator: "\n").map(String.init) == target.arguments)

      // A route that answers the probe is left alone.
      let revision = client.connectionRevision
      client.systemWoke()
      try await Task.sleep(for: .milliseconds(500))
      #expect(client.connected && client.connectionRevision == revision)

      // One that does not (the bridge is stopped, as a lost network stops it) is ended and dialled.
      let pidText = try String(contentsOf: pidFile, encoding: .utf8)
      let bridge = try #require(pid_t(pidText.trimmingCharacters(in: .whitespacesAndNewlines)))
      kill(bridge, SIGSTOP)
      defer { kill(bridge, SIGCONT) }
      client.systemWoke(probe: .milliseconds(200))
      // The route ends with the probe; the program's end (a signal it cannot take while stopped)
      // is delivered once it runs again.
      try await Task.sleep(for: .milliseconds(700))
      kill(bridge, SIGCONT)
      try await until { client.connected && client.connectionRevision > revision }
      #expect(client.connectionRevision > revision)
      // The route's program ends with the client before the engine does.
      client.stop()
    }
  }
#endif
