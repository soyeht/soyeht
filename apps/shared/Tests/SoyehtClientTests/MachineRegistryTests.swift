#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  /// Hands each machine the program of its own destination, so that the order the machines dial
  /// in decides nothing.
  private final class PerMachineLauncher: ProgramLauncher, @unchecked Sendable {
    private let lock = NSLock()
    private let scripts: [String: @Sendable (Int) -> ScriptedPipe]
    private var started: [String: Int] = [:]

    init(_ scripts: [String: @Sendable (Int) -> ScriptedPipe]) { self.scripts = scripts }

    func launches(_ destination: String) -> Int { lock.withLock { started[destination] ?? 0 } }

    func launch(arguments: [String]) throws -> any ProgramPipe {
      let destination = arguments[arguments.count - 2]
      let count = lock.withLock { () -> Int in
        started[destination, default: 0] += 1
        return started[destination] ?? 0
      }
      guard let script = scripts[destination] else { throw ClientFailure.disconnected }
      return script(count)
    }
  }

  final class MemoryStore: MachineStore, @unchecked Sendable {
    private let lock = NSLock()
    private var machines: [SavedMachine] = []
    var failing = false
    func load() throws -> [SavedMachine] { lock.withLock { machines } }
    func save(_ machines: [SavedMachine]) throws {
      if lock.withLock({ failing }) { throw CocoaError(.fileWriteUnknown) }
      lock.withLock { self.machines = machines }
    }
  }

  private struct UnreadableStore: MachineStore {
    func load() throws -> [SavedMachine] { throw CocoaError(.fileReadCorruptFile) }
    func save(_ machines: [SavedMachine]) throws {
      Issue.record("a file that could not be read was written over")
    }
  }

  @MainActor @Suite struct MachineRegistryRules {
    private func claiming(_ engineId: String) -> @Sendable (Int) -> ScriptedPipe {
      { _ in
        ScriptedPipe(
          output: [Greeting.line + ((try? Greeting.challenge(engineId: engineId)) ?? Data())],
          ends: false)
      }
    }

    private func registry(
      _ scripts: [String: @Sendable (Int) -> ScriptedPipe], store: MemoryStore = MemoryStore()
    ) throws -> (MachineRegistry, PerMachineLauncher) {
      let launcher = PerMachineLauncher(scripts)
      var count = 0
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: launcher,
        makeId: {
          count += 1
          return "m\(count)"
        })
      return (registry, launcher)
    }

    /// A registry with the paired machine `m1` on the engine `e1`, first, and `m2` on `e2`.
    private func pairedMachine() throws -> (MachineRegistry, MachineHandle) {
      let store = MemoryStore()
      try store.save([
        SavedMachine(id: "m1", name: "Me", route: .paired, engineId: "e1"),
        SavedMachine(id: "m2", name: "Box", route: .paired, engineId: "e2"),
      ])
      let vault = MemoryVault()
      try vault.save(savedAccess(engineId: "e1"), machineId: "m1")
      try vault.save(savedAccess(engineId: "e2"), machineId: "m2")
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: nil, vault: vault)
      let handle = try #require(registry.handles.first)
      return (registry, handle)
    }

    @Test func aMachineIsSavedWithItsFirstIdAndAnotherIdLaterIsAChangedEngine() async throws {
      let store = MemoryStore()
      let (registry, _) = try registry(
        ["ana@box": { [e1 = claiming("e1"), e2 = claiming("e2")] in $0 == 1 ? e1($0) : e2($0) }],
        store: store)
      let handle = try registry.add(name: "", target: "ana@box")
      #expect(handle.machine.name == "ana@box")
      #expect(await settles(within: 3000) { handle.machine.engineId == "e1" })
      #expect(try store.load().first?.engineId == "e1")
      // The same machine answers with another engine: nothing but the handshake is sent, and
      // it is asked about, not dialled again.
      let first = handle.client
      first.stop()
      first.start()
      #expect(await settles(within: 3000) { handle.client.routeProblem != nil })
      #expect(handle.client.connectionText == ClientPolicy.machineEngineChanged)
      #expect(handle.machine.engineId == "e1")
      // Confirming changes nothing when the file cannot be written.
      store.failing = true
      #expect(throws: CocoaError.self) { try registry.confirmChange(of: handle.id) }
      #expect(handle.client === first && handle.machine.engineId == "e1")
      #expect(handle.client.connectionText == ClientPolicy.machineEngineChanged)
      store.failing = false
      // Confirming records the new id, with a client that holds nothing of the old engine's.
      try registry.confirmChange(of: handle.id)
      #expect(handle.client !== first)
      #expect(handle.machine.engineId == "e2")
      #expect(try store.load().first?.engineId == "e2")
      registry.stop()
    }

    @Test func aSecondRouteToOneEngineIsRefusedAndTheLocalEngineClosesAnSshOne() async throws {
      let (registry, launcher) = try registry([
        "a": claiming("e1"), "b": claiming("e1"),
      ])
      let first = try registry.add(name: "A", target: "a")
      #expect(await settles(within: 3000) { first.machine.engineId == "e1" })
      let second = try registry.add(name: "B", target: "b")
      #expect(await settles(within: 3000) { second.client.routeProblem != nil })
      #expect(second.client.connectionText == ClientPolicy.machineSameEngine)
      #expect(first.client.routeProblem == nil)
      #expect(launcher.launches("b") == 1)
      // The local engine answers with the id of the first machine: that route is the one closed.
      #expect(registry.local.identityGate?("e1") == .admitted)
      guard case .engine(.sameEngine)? = first.client.routeProblem else {
        Issue.record("the route of the first machine was not closed")
        return
      }
      registry.stop()
    }

    @Test func noMachineIsAddedWhileTheFileCannotBeRead() async throws {
      let launcher = ScriptedLauncher([{ ScriptedPipe() }])
      let vault = MemoryVault()
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: UnreadableStore(), launcher: launcher,
        vault: vault)
      #expect(registry.loadFailed)
      #expect(throws: MachineError.listUnreadable) { try registry.add(name: "", target: "a@b") }
      // Refused before the pairing, so the other machine is left with no device of this one.
      await #expect(throws: MachineError.listUnreadable) {
        try await registry.addPaired(
          name: "", link: "soyeht-next://pair", session: PairingSession(), deviceName: "Mac")
      }
      #expect(registry.handles.isEmpty && launcher.launches.isEmpty && vault.count == 0)
      let words = MachineError.listUnreadable.localizedDescription
      #expect(words.contains(ClientPolicy.machineListUnreadable))
      #expect(words.hasPrefix(ClientPolicy.machineNotSaved))
    }

    @Test func aPairedRouteToTheLocalEngineGivesWayAndTheLocalOneIsAdmitted() async throws {
      let (registry, handle) = try pairedMachine()
      #expect(registry.local.identityGate?("e1") == .admitted)
      #expect(handle.status.state == .sameEngine)
      #expect(handle.status.text == ClientPolicy.machineSameEngine)
      // Another machine that leaves does not bring it back beside the local one.
      registry.revoker = countingRevokeDial {}
      registry.revokeWait = .seconds(600)
      #expect(try await registry.remove("m2") == .removed)
      #expect(handle.status.state == .sameEngine)
    }

    @Test func theLogoutWarningStaysDismissedForThatMachineAlone() throws {
      let (registry, _) = try registry(["a": claiming("e1"), "b": claiming("e2")])
      let (a, b) = (
        try registry.add(name: "A", target: "a"), try registry.add(name: "B", target: "b")
      )
      registry.stop()
      for handle in [a, b] { handle.client.remote.keepsRunningAfterLogout = false }
      #expect(a.lingerWarning?.text == ClientPolicy.machineLingerWarning)
      a.dismissLingerWarning()
      #expect(a.lingerWarning == nil && b.lingerWarning != nil)
      // "Check again" answering the same does not bring it back.
      a.client.remote.keepsRunningAfterLogout = false
      #expect(a.lingerWarning == nil)
    }

    @Test func aMachineIsConnectingUntilADialHasEnded() throws {
      let (registry, _) = try registry(["a": claiming("e1")])
      let handle = try registry.add(name: "A", target: "a")
      // Nothing was awaited since the dial began, so it has not ended.
      #expect(!handle.client.remote.hasEnded && handle.status.state == .connecting)
      registry.stop()
      // The state is what the client did, not what its text reads.
      handle.client.connectionText = ActiveProfile.values.connectingText
      #expect(handle.client.remote.hasEnded && handle.status.state == .notReachable)
    }

    @Test func eachMachineReconnectsOnItsOwnAndTheOthersAreLeftAlone() async throws {
      let (registry, launcher) = try registry([
        "a": { _ in ScriptedPipe(status: 255) }, "b": claiming("e2"),
      ])
      let lost = try registry.add(name: "A", target: "a")
      let other = try registry.add(name: "B", target: "b")
      #expect(await settles(within: 3000) { launcher.launches("a") == 1 })
      #expect(await settles(within: 3000) { other.machine.engineId == "e2" })
      let revision = other.client.connectionRevision
      lost.client.systemWoke()
      #expect(await settles(within: 1000) { launcher.launches("a") == 2 })
      #expect(launcher.launches("b") == 1 && other.client.connectionRevision == revision)
      #expect(other.client.routeProblem == nil && other.machine.engineId == "e2")
      registry.stop()
    }

    @Test func theFileKeepsWhatABuildThatCannotDialAnSshMachineDoesNotShow() async throws {
      let store = MemoryStore()
      let target = try #require(SSHTarget(parsing: "ana@box"))
      try store.save([
        SavedMachine(id: "m1", name: "Box", route: .ssh(target), engineId: "e1")
      ])
      let phone = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: nil)
      #expect(phone.handles.isEmpty)
      #expect(throws: MachineError.sshUnavailable) { try phone.add(name: "", target: "ana@box") }
      let refusals: [MachineError] = [
        .notATarget, .sshUnavailable, .pairingUnavailable, .alreadyHere(.removed),
        .listUnreadable,
      ]
      // Each refusal has words of its own, not the system's "the operation couldn't be completed".
      #expect(Set(refusals.map(\.localizedDescription)).count == refusals.count)
      #expect(refusals.allSatisfy { $0.errorDescription != nil })
      #expect(throws: MachineError.notATarget) {
        try MachineRegistry(
          local: EngineClient(socket: ""), store: store,
          launcher: ScriptedLauncher([{ ScriptedPipe() }])
        ).add(name: "", target: "not a target")
      }
      try await phone.remove("none")
      #expect(try store.load().map(\.id) == ["m1"])
      let mac = MachineRegistry(
        local: EngineClient(socket: ""), store: store,
        launcher: ScriptedLauncher([{ ScriptedPipe() }]))
      #expect(mac.handles.map(\.machine.engineId) == ["e1"])
    }

    @Test func aNameAnEngineSendsIsShownWithoutWhatHidesText() {
      #expect(EngineClient.shown("gpu\u{202E}-box\u{7}\n") == "gpu-box")
      #expect(EngineClient.shown("\u{200B}\u{0}") == nil)
      #expect(EngineClient.shown(String(repeating: "a", count: 300))?.utf8.count == 128)
    }

    @Test func theMachinesAreKeptInTheAppsOwnFileAndNothingElseOfThem() throws {
      let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent("sn-next-machines-" + UUID().uuidString.prefix(8))
      defer { try? FileManager.default.removeItem(at: directory) }
      let store = FileMachineStore(url: directory.appendingPathComponent("machines.json"))
      #expect(try store.load().isEmpty)
      let target = try #require(SSHTarget(parsing: "ana@box:2222"))
      let saved = [
        SavedMachine(id: "m1", name: "Box", route: .ssh(target), engineId: "e1"),
        SavedMachine(id: "m2", name: "Mac", route: .paired, engineId: nil),
      ]
      try store.save(saved)
      #expect(try store.load() == saved)
    }

    @Test func aMachineIsNotRemovedWhenTheFileCannotBeWritten() async throws {
      let store = MemoryStore()
      let (registry, _) = try registry(["ana@box": claiming("e1")], store: store)
      let handle = try registry.add(name: "", target: "ana@box")
      store.failing = true
      await #expect(throws: CocoaError.self) { try await registry.remove(handle.id) }
      #expect(!registry.removing.contains(handle.id))
      #expect(registry.handles.map(\.id) == [handle.id])
      store.failing = false
      try await registry.remove(handle.id)
      #expect(registry.handles.isEmpty && registry.removing.isEmpty)
      #expect(try store.load().isEmpty)
    }

    @Test func removingAMachineMarksItInFlightAndIgnoresDuplicateRemoval() async throws {
      let (registry, handle) = try pairedMachine()
      handle.client.connected = true
      var reply: CheckedContinuation<JsonValue, any Error>?
      var started: CheckedContinuation<Void, Never>?
      var calls = 0
      handle.client.requestStub = { method, _ in
        guard method == .deviceRevoke else { throw ClientFailure.invalidFrame }
        calls += 1
        started?.resume()
        started = nil
        return try await withCheckedThrowingContinuation { reply = $0 }
      }
      let first = Task { try await registry.remove("m1") }
      if reply == nil { await withCheckedContinuation { started = $0 } }
      #expect(registry.removing.contains("m1"))
      // A second concurrent removal does nothing and does not send another revoke.
      let duplicate = try await registry.remove("m1")
      #expect(duplicate == .removed && calls == 1)
      reply?.resume(returning: .object(["deviceId": .string("d1")]))
      let result = try await first.value
      #expect(
        result == .removed && !registry.removing.contains("m1")
          && registry.handles.map(\.id) == ["m2"])
    }

    @Test func aMachineThatCannotBeSavedIsNotHalfAdded() async throws {
      let store = MemoryStore()
      let (registry, launcher) = try registry(["ana@box": claiming("e1")], store: store)
      store.failing = true
      #expect(throws: CocoaError.self) { try registry.add(name: "", target: "ana@box") }
      #expect(registry.handles.isEmpty)
      try await Task.sleep(for: .milliseconds(100))
      #expect(launcher.launches("ana@box") == 0)
    }

    @Test func theFileOfMachinesIsOwnerOnlyAndAnEntryOutsideTheGrammarIsRefused() throws {
      let directory = FileManager.default.temporaryDirectory
        .appendingPathComponent("sn-next-machines-" + UUID().uuidString.prefix(8))
      defer { try? FileManager.default.removeItem(at: directory) }
      let file = directory.appendingPathComponent("machines.json")
      let store = FileMachineStore(url: file)
      let target = try #require(SSHTarget(parsing: "ana@box:2222"))
      try store.save([SavedMachine(id: "m1", name: "Box", route: .ssh(target), engineId: "e1")])
      func mode(_ url: URL) throws -> Int {
        let attributes = try FileManager.default.attributesOfItem(atPath: url.path)
        return (attributes[.posixPermissions] as? Int) ?? -1
      }
      #expect(try mode(file) == 0o600)
      #expect(try mode(directory) == 0o700)
      // A second save replaces the file and leaves nothing beside it.
      try store.save([])
      #expect(try mode(file) == 0o600)
      #expect(try FileManager.default.contentsOfDirectory(atPath: directory.path).count == 1)
      let bad = Data(
        #"[{"id":"m1","name":"x","route":{"ssh":{"_0":"-oProxyCommand=x@a"}}}]"#.utf8)
      try bad.write(to: file)
      #expect(throws: DecodingError.self) { try store.load() }
      let fields = Data(
        #"[{"id":"m1","name":"x","route":{"ssh":{"_0":{"user":"-oX","host":"a b;c","port":-7}}}}]"#
          .utf8)
      try fields.write(to: file)
      #expect(throws: DecodingError.self) { try store.load() }
    }

    @Test func eachStateOfAMachineHasItsWordsItsCommandAndItsAction() async throws {
      let (registry, _) = try registry([
        "ana@a": { _ in ScriptedPipe(standardError: "Permission denied (publickey).", status: 255)
        },
        "b": { _ in ScriptedPipe(status: 255) }, "c": claiming("e1"), "d": claiming("e1"),
      ])
      let (a, b) = (
        try registry.add(name: "A", target: "ana@a:22"), try registry.add(name: "B", target: "b")
      )
      let c = try registry.add(name: "C", target: "c")
      #expect(await settle { c.machine.engineId == "e1" })
      #expect(c.status.state == .connecting)
      #expect(c.status.confirmTitle == nil && !c.status.canTryAgain)
      let d = try registry.add(name: "D", target: "d")
      #expect(await settle { a.client.routeProblem != nil && d.client.routeProblem != nil })
      #expect(a.status.state == .needsPerson && a.status.canTryAgain)
      #expect(
        a.status.text == ClientPolicy.machineNeedsLogin && a.status.command == "ssh -p 22 ana@a")
      #expect(
        d.status
          == MachineStatus(state: .sameEngine, text: ClientPolicy.machineSameEngine, command: nil))
      #expect(await settle { b.status.state == .notReachable })
      #expect(b.status.text == ClientPolicy.machineUnreachable)
      registry.stop()
    }

    @Test func everySharedCaseOfAPressShowsAsItSays() throws {
      let cases = ContractVector.cases(try ContractVector.load("machine-try-again"), "cases")
      #expect(cases.count >= 7)
      for item in cases {
        let since = item["sinceMinimumMs"].int.map {
          MachineStatus.tryingMinimum + .milliseconds($0)
        }
        let shown = MachineStatus.showsTrying(
          dialling: try #require(item["dialling"].bool), sincePress: since)
        #expect(shown == item["showsTrying"].bool, "\(item["name"].string ?? "")")
      }
    }

    @Test func aPressOfTryAgainShowsAsTakenEvenWhenTheMachineRefusesAtOnce() async throws {
      let (registry, launcher) = try registry([
        "a": { _ in ScriptedPipe(status: 255) },
        "b": { _ in ScriptedPipe(standardError: "Permission denied (publickey).", status: 255) },
      ])
      for (target, state) in [("a", MachineStatus.State.notReachable), ("b", .needsPerson)] {
        let handle = try registry.add(name: target, target: target)
        #expect(await settles(within: 3000) { handle.status.state == state })
        handle.tryAgain(at: .now + .seconds(60))
        #expect(await settles(within: 3000) { launcher.launches(target) >= 2 })
        // The dial has ended, and the press still shows.
        #expect(
          await settles(within: 3000) {
            !handle.client.remote.dialling && handle.status.state == state
          })
        #expect(handle.status.isDialling && handle.status.retryTitle == "Trying…")
        // A later press takes over the time of the one before it.
        handle.tryAgain(at: .now - .seconds(60))
        #expect(
          await settles(within: 3000) {
            handle.status.state == state && handle.status.retryTitle == "Try again"
          })
      }
      registry.stop()
    }

    @Test func theWindowShowsOneEngineAndAMachineThatGoesLeavesItOnTheLocalOne() async throws {
      let (registry, _) = try registry(["a": claiming("e1")])
      #expect(registry.active === registry.local)
      let handle = try registry.add(name: "A", target: "a")
      registry.select(.machine("none"))
      #expect(registry.selection == .local)
      registry.select(.machine(handle.id))
      #expect(registry.active === handle.client)
      #expect(
        handle.client.remote.scope == handle.id && handle.client.drafts !== registry.local.drafts)
      try await registry.remove(handle.id)
      #expect(registry.selection == .local && registry.active === registry.local)
    }

    /// The words of an empty window are about the computer in view: with this computer's engine
    /// running or not, a machine that refuses the connection says only what is so of that machine.
    @Test func aMachineOutOfReachIsNeverShownAsThisComputersEngine() async throws {
      let (registry, _) = try registry(["b": { _ in ScriptedPipe(status: 255) }])
      #expect(registry.engineInView == .thisComputerDown)
      let handle = try registry.add(name: "B", target: "b")
      registry.select(.machine(handle.id))
      #expect(await settles(within: 3000) { handle.status.state == .notReachable })
      registry.stop()
      for running in [false, true] {
        registry.local.connected = running
        #expect(registry.engineInView == .machineAway(name: "B", status: handle.status))
      }
      handle.client.connected = true
      #expect(registry.engineInView == .answers(needsSetup: true))
      handle.client.connected = false
      #expect(registry.engineInView == .machineAway(name: "B", status: handle.status))
      registry.select(.local)
      #expect(registry.engineInView == .answers(needsSetup: true))
    }

    @Test func removingAMachineSendsWhatWasTypedThereFirst() async throws {
      let (registry, _) = try registry(["b": { _ in ScriptedPipe(status: 255) }])
      let handle = try registry.add(name: "B", target: "b")
      handle.client.stop()
      // The machine's client, holding an edit that its engine takes when it is sent again.
      let engine = FakeFileEngine(lines: ["one"])
      try await engine.open()
      await engine.typeWithAnUnreadableAnswer()
      engine.unreadableAnswer = nil
      handle.client = engine.client
      #expect(engine.lines == ["one"])

      try await registry.remove(handle.id)

      #expect(engine.lines == ["one!"])
      #expect(registry.handles.isEmpty)
    }

    @Test func twoMachinesWithTheSameNameOrTheLocalNameShowTheirAddress() throws {
      let store = MemoryStore()
      try store.save([SavedMachine(id: "p1", name: "Solo", route: .paired, engineId: "e9")])
      let vault = MemoryVault()
      try vault.save(savedAccess(engineId: "e9"), machineId: "p1")
      let launcher = PerMachineLauncher([
        "ana@box1": claiming("e1"), "ana@box2": claiming("e2"),
        "ana@solo": claiming("e3"), "ana@other": claiming("e4"),
      ])
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: launcher, vault: vault)
      let box1 = try registry.add(name: "Box", target: "ana@box1")
      let box2 = try registry.add(name: "Box", target: "ana@box2")
      let solo = try registry.add(name: "Solo", target: "ana@solo")
      let likeLocal = try registry.add(name: "This Mac", target: "ana@other")
      let unique = try registry.add(name: "Unique", target: "ana@box1")
      let paired = try #require(registry.handles.first { $0.id == "p1" })
      registry.stop()
      for handle in registry.handles { handle.client.connected = true }

      #expect(registry.switcherDetail(for: unique, localName: "This Mac") == nil)
      #expect(registry.switcherDetail(for: box1, localName: "This Mac") == "ana@box1")
      #expect(registry.switcherDetail(for: box2, localName: "This Mac") == "ana@box2")
      #expect(registry.switcherDetail(for: likeLocal, localName: "This Mac") == "ana@other")
      #expect(registry.switcherDetail(for: solo, localName: "This Mac") == "ana@solo")
      #expect(registry.switcherDetail(for: paired, localName: "This Mac") == paired.address)
      #expect(paired.address != nil)

      box1.client.connected = false
      #expect(
        registry.switcherDetail(for: box1, localName: "This Mac")
          == "ana@box1 \u{B7} \(box1.status.text)")
    }

    @Test func preferencesFooterSaysReconnectingOnlyWhileDialling() {
      func away(_ state: MachineStatus.State, dialling: Bool = false) -> String {
        let status = MachineStatus(state: state, text: "", command: nil, isDialling: dialling)
        return EngineInView.machineAway(name: "Box", status: status).statusLine
      }
      #expect(EngineInView.answers(needsSetup: false).statusLine == "Engine connected · ACP v1")
      #expect(EngineInView.thisComputerDown.statusLine == "Engine reconnecting · ACP v1")
      #expect(away(.connecting) == "Engine reconnecting · ACP v1")
      #expect(away(.notReachable) == "Engine reconnecting · ACP v1")
      #expect(away(.needsPerson, dialling: true) == "Engine reconnecting · ACP v1")
      for stopped: MachineStatus.State in [.needsPerson, .changed, .sameEngine, .revoked] {
        #expect(away(stopped) == "Engine disconnected · ACP v1")
      }
    }

    private func sshWelcome(protocolVersion: Int64) -> JsonValue {
      .object([
        "engineVersion": .string("1"), "protocolVersion": .integer(protocolVersion),
        "connectionId": .string("c"), "role": .string("human_local"),
        "capabilities": .array([]), "dbId": .string("d"),
      ])
    }

    @Test func anSshEngineWithAnUnsupportedProtocolVersionStopsRetrying() async throws {
      let (registry, launcher) = try registry(["ana@box": claiming("e1")])
      let handle = try registry.add(name: "Box", target: "ana@box")
      handle.client.stop()
      handle.client.requestStub = { method, _ in
        guard method == .hello else { throw ClientFailure.invalidFrame }
        return sshWelcome(protocolVersion: 999)
      }
      let launchesBefore = launcher.launches("ana@box")
      handle.client.start()
      #expect(await settles(within: 1500) { handle.client.routeProblem != nil })
      #expect(handle.status.state == .needsPerson)
      #expect(handle.status.text == RouteEndReason.version.text)
      #expect(launcher.launches("ana@box") == launchesBefore + 1)
      registry.stop()
    }

    @Test func aDisplacedSameEngineMachineRetriesAfterTheHolderLeavesOrMoves() async throws {
      let (registry, launcher) = try registry([
        "a": { [e1 = claiming("e1"), e2 = claiming("e2")] in $0 == 1 ? e1($0) : e2($0) },
        "b": claiming("e1"),
        "c": claiming("e1"),
      ])
      let a = try registry.add(name: "A", target: "a")
      #expect(await settles(within: 1500) { a.machine.engineId == "e1" })
      let b = try registry.add(name: "B", target: "b")
      #expect(await settles(within: 1500) { b.status.state == .sameEngine })
      // A moves to e2 and the person confirms: B retries and claims e1.
      a.client.stop()
      a.client.start()
      #expect(await settles(within: 1500) { a.status.state == .changed })
      try registry.confirmChange(of: a.id)
      #expect(
        await settles(within: 1500) {
          b.machine.engineId == "e1" && b.client.routeProblem == nil
        })
      #expect(launcher.launches("b") >= 2)
      // C is displaced by B on e1; removing B lets C retry and claim e1.
      let c = try registry.add(name: "C", target: "c")
      #expect(await settles(within: 1500) { c.status.state == .sameEngine })
      try await registry.remove(b.id)
      #expect(
        await settles(within: 1500) {
          c.machine.engineId == "e1" && c.client.routeProblem == nil
        })
      #expect(launcher.launches("c") >= 2)
      registry.stop()
    }

    @Test func confirmingAChangedEngineAlreadyHeldByAnotherOrLocalIsRefused() async throws {
      let store = MemoryStore()
      let (registry, _) = try registry(
        [
          "a": { [e1 = claiming("e1"), e2 = claiming("e2")] in $0 == 1 ? e1($0) : e2($0) },
          "b": claiming("e2"),
          "c": { [e4 = claiming("e4"), e3 = claiming("e3")] in $0 == 1 ? e4($0) : e3($0) },
        ], store: store)
      let a = try registry.add(name: "A", target: "a")
      #expect(await settles(within: 1500) { a.machine.engineId == "e1" })
      a.client.stop()
      a.client.start()
      #expect(await settles(within: 1500) { a.status.state == .changed })
      let b = try registry.add(name: "B", target: "b")
      #expect(await settles(within: 1500) { b.machine.engineId == "e2" })
      #expect(throws: MachineError.alreadyHere(.removed)) { try registry.confirmChange(of: a.id) }
      #expect(a.status.state == .sameEngine && a.machine.engineId == "e1")
      #expect(try store.load().first { $0.id == a.id }?.engineId == "e1")

      let c = try registry.add(name: "C", target: "c")
      #expect(await settles(within: 1500) { c.machine.engineId == "e4" })
      c.client.stop()
      c.client.start()
      #expect(await settles(within: 1500) { c.status.state == .changed })
      #expect(registry.local.identityGate?("e3") == .admitted)
      #expect(throws: MachineError.alreadyHere(.removed)) { try registry.confirmChange(of: c.id) }
      #expect(c.status.state == .sameEngine && c.machine.engineId == "e4")
      #expect(try store.load().first { $0.id == c.id }?.engineId == "e4")
      registry.stop()
    }

    private func countingRevokeDial(
      _ hit: @escaping @MainActor () -> Void
    ) -> (DeviceCredential) -> EngineClient {
      { _ in
        let client = EngineClient(socket: "")
        client.connected = true
        client.requestStub = { method, _ in
          guard method == .deviceRevoke else { throw ClientFailure.invalidFrame }
          hit()
          return .object(["deviceId": .string("d1")])
        }
        return client
      }
    }

    @Test func aCancelledPairingIsNotKeptAndRevokesItsCredential() async throws {
      let store = MemoryStore()
      let vault = MemoryVault()
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: nil, vault: vault)
      var revoked = 0
      registry.revoker = countingRevokeDial { revoked += 1 }
      registry.revokeWait = .seconds(600)
      let credential = try savedAccess(engineId: "e1")
      let task = Task { @MainActor in
        withUnsafeCurrentTask { $0?.cancel() }
        return try await registry.keepPaired(
          credential, name: "Box", address: credential.address, vault: vault)
      }
      await #expect(throws: CancellationError.self) { _ = try await task.value }
      #expect(revoked == 1 && vault.count == 0 && registry.handles.isEmpty)
      #expect(try store.load().isEmpty)
    }

    @Test func removingAPairedMachineRevokesWhenDisconnectedAndResendsOnRedial() async throws {
      let (disconnected, handle) = try pairedMachine()
      var disconnectedRevokes = 0
      disconnected.revoker = countingRevokeDial { disconnectedRevokes += 1 }
      disconnected.revokeWait = .seconds(600)
      #expect(!handle.client.connected)
      #expect(try await disconnected.remove(handle.id) == .removed)
      #expect(disconnectedRevokes == 1 && disconnected.handles.map(\.id) == ["m2"])

      let (redialed, live) = try pairedMachine()
      live.client.connected = true
      live.client.requestStub = { method, _ in
        guard method == .deviceRevoke else { throw ClientFailure.invalidFrame }
        throw ClientFailure.disconnected
      }
      var redialRevokes = 0
      redialed.revoker = countingRevokeDial { redialRevokes += 1 }
      redialed.revokeWait = .seconds(600)
      #expect(try await redialed.remove(live.id) == .removed)
      #expect(redialRevokes == 1 && redialed.handles.map(\.id) == ["m2"])
    }
  }
#endif
