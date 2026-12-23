#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  @MainActor @Suite struct TwoEnginesInOneWindow {
    /// The engine of this computer and a second one reached through `soyeht connect`, each with
    /// its own connection, panes and reconnect (contract 22, rules 2 and 3).
    @Test func twoEnginesAreHeldApartAndEachReconnectsOnItsOwn() async throws {
      guard let local = EngineFixture(), let remote = EngineFixture() else { return }
      let program = try remote.bridgeProgram()
      let localClient = EngineClient(socket: local.socketPath)
      let registry = MachineRegistry(
        local: localClient, store: MemoryStore(),
        launcher: SSHProcessLauncher(executable: program.ssh))
      defer { registry.stop() }
      try await local.start()
      try await remote.startEngineOnly()
      localClient.start()
      let handle = try registry.add(name: "Server", target: "ana@gpu-box")
      let machine = handle.client
      defer {
        remote.tearDown(machine)
        local.tearDown(localClient)
      }
      try await until { localClient.connected && machine.connected }
      #expect(machine.route == .ssh && localClient.route == .local)
      #expect(handle.machine.engineId?.isEmpty == false)
      #expect(machine.machineName?.isEmpty == false)

      // A move is given both, each by the engine that answers for it (contract 26, section 10.2).
      let out = try #require(localClient.moveRoute?())
      let back = try #require(machine.moveRoute?())
      #expect(out.targets.map(\.name) == ["Server"] && out.targets.first?.offersMove == true)
      #expect(back.targets.map(\.name) == [localClient.machineName] && back.here == "Server")
      #expect(back.targets.map(\.engineId) == [out.source.peer.engineId])
      let known = try await out.targets[0].party.machine.call(
        .moveStatus, .encoded(MoveStatusParams()))
      #expect(try known.decoded(MoveStatusResult.self).moves.isEmpty)

      var screens = (local: Data(), remote: Data())
      localClient.terminalOutput = { bytes, _ in screens.local.append(bytes) }
      machine.terminalOutput = { bytes, _ in screens.remote.append(bytes) }
      let localPane = try await localClient.createTerminalPane(directory: local.directory.path)
      let remotePane = try await machine.createTerminalPane(directory: remote.directory.path)
      try await until { localClient.selectedPane?.pid != nil && machine.selectedPane?.pid != nil }
      #expect(localClient.panes.map(\.paneId) == [localPane])
      #expect(machine.panes.map(\.paneId) == [remotePane])
      machine.input(Data("printf 'ONLY_%s\\n' THERE\r".utf8))
      try await until { String(decoding: screens.remote, as: UTF8.self).contains("ONLY_THERE") }
      #expect(!String(decoding: screens.local, as: UTF8.self).contains("ONLY_THERE"))

      // The second engine restarts: its route is dialled again while the first is left alone.
      let (localRevision, remoteRevision) = (
        localClient.connectionRevision, machine.connectionRevision
      )
      remote.engine?.terminate()
      remote.engine?.waitUntilExit()
      try await until { !machine.connected }
      #expect(localClient.connected && localClient.connectionRevision == localRevision)
      remote.engine = try remote.launch("soyeht-engine")
      try await until { machine.connected && machine.connectionRevision > remoteRevision }
      #expect(localClient.connectionRevision == localRevision)
      #expect(machine.routeProblem == nil && handle.client === machine)
    }
  }
#endif
