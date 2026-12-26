#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// The new-pane form's terminal harness through the real engine: the catalogue says a terminal
  /// can start it, the form creates the pane, the engine starts the program with its hooks, and
  /// the pane says which harness it runs. A program of the test stands in for the harness, found
  /// on the `PATH` of the fixture's own shell: it keeps its arguments and then runs under the
  /// harness's name, as the engine's terminal scan reads it.
  @MainActor @Test func aTerminalStartedWithAHarnessSaysWhichOneItRuns() async throws {
    let fixture = try #require(EngineFixture())
    let client = EngineClient(socket: fixture.socketPath)
    defer { fixture.tearDown(client) }
    let bin = fixture.directory.appendingPathComponent("bin")
    let arguments = fixture.directory.appendingPathComponent("arguments")
    let banner = fixture.directory.appendingPathComponent("banner")
    try FileManager.default.createDirectory(at: bin, withIntermediateDirectories: false)
    try "STAND_IN_READY\n".write(to: banner, atomically: true, encoding: .utf8)
    // The adapter of an agent pane starts through a package runner, which only has to exist.
    let programs = [
      "npx": "#!/bin/sh\nexit 0\n",
      "claude": "#!/bin/bash\nprintf '%s\\n' \"$@\" > '\(arguments.path)'\n"
        + "exec -a claude /bin/cat '\(banner.path)' -\n",
    ]
    for (name, script) in programs {
      let program = bin.appendingPathComponent(name)
      try script.write(to: program, atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes(
        [.posixPermissions: 0o700], ofItemAtPath: program.path)
    }
    let shellFile = fixture.directory.appendingPathComponent(".zshrc")
    let settings = try String(contentsOf: shellFile, encoding: .utf8)
    try (settings + "export PATH='\(bin.path)':$PATH\n").write(
      to: shellFile, atomically: true, encoding: .utf8)
    fixture.engineEnvironment["SHELL"] = "/bin/zsh"
    try await fixture.startAndConnect(client)

    let harnessId = "registry.claude-acp"
    client.refreshHarnesses(rescan: true)
    try await until {
      TerminalHarnessModel.offered(client.harnesses).contains { $0.id == harnessId }
    }
    var form = NewPaneForm(kind: .terminal, directory: fixture.directory.path)
    form.terminalHarness = harnessId
    #expect(form.canCreate(harnesses: client.harnesses))

    let paneId = try await client.createPane(form)

    try await until { client.pane(paneId)?.terminalHarness != nil }
    let pane = try #require(client.pane(paneId))
    #expect(pane.mode == .terminal)
    #expect(pane.terminalHarness?.id == harnessId)
    // One name everywhere: the picker's, the pane's and the header's.
    let offered = try #require(client.harnesses.first { $0.id == harnessId })
    #expect(TerminalHarnessBadge(pane: pane)?.title == offered.name)
    #expect(offered.name == "Claude")
    #expect(pane.name == "Claude Terminal")
    // Started with its hooks, which is what a shell the person types in lacks.
    let given = try String(contentsOf: arguments, encoding: .utf8).split(separator: "\n")
    #expect(given.contains("--settings") && given.contains("--session-id"))
  }
#endif
