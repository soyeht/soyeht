#if os(macOS)
  import Foundation
  import SoyehtProtocol
  import Testing

  @testable import SoyehtClient

  final class MemoryVault: MachineVault, @unchecked Sendable {
    private let lock = NSLock()
    private var credentials: [String: DeviceCredential] = [:]
    func load(machineId: String) throws -> DeviceCredential? {
      lock.withLock { credentials[machineId] }
    }
    func save(_ credential: DeviceCredential, machineId: String) throws {
      lock.withLock { credentials[machineId] = credential }
    }
    func forget(machineId: String) throws { lock.withLock { credentials[machineId] = nil } }
    var count: Int { lock.withLock { credentials.count } }
  }

  /// A computer paired with an engine as a device, against the real engine (contract 22, section 5).
  @MainActor @Suite struct PairedMachine {
    private struct Rig {
      let fixture: (bins: URL, data: URL, output: FileHandle)
      let supervisor: Process
      var engine: Process?
      let host: EngineClient
      let registry: MachineRegistry
      let vault: MemoryVault
      let store: MemoryStore
    }

    private func start() async throws -> Rig {
      let fixture = try preparePhoneFixture()
      let supervisor = try launchPhoneProcess(
        "soyeht-ptyd", bins: fixture.bins, data: fixture.data, output: fixture.output)
      try await phoneWait {
        FileManager.default.fileExists(
          atPath: fixture.data.appendingPathComponent("ptyd.sock").path)
      }
      let engine = try launchPhoneProcess(
        "soyeht-engine-test", bins: fixture.bins, data: fixture.data, output: fixture.output)
      let host = EngineClient(socket: fixture.data.appendingPathComponent("engine.sock").path)
      host.start()
      try await phoneWait("the engine's own client did not connect") { host.connected }
      let vault = MemoryVault()
      let store = MemoryStore()
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store, launcher: nil, vault: vault)
      // The suite shares one main actor: how long an answer takes says nothing of the engine.
      registry.revokeWait = .seconds(600)
      return Rig(
        fixture: fixture, supervisor: supervisor, engine: engine, host: host,
        registry: registry, vault: vault, store: store)
    }

    private func stop(_ rig: Rig) {
      rig.registry.stop()
      cleanPhoneFixture(
        phone: nil, local: rig.host, engine: rig.engine, supervisor: rig.supervisor,
        bins: rig.fixture.bins, data: rig.fixture.data, output: rig.fixture.output)
    }

    /// Pairs the registry's computer with the engine, the person allowing it at the engine.
    private func pair(_ rig: Rig) async throws -> MachineHandle {
      try await approvedPairing(rig).value
    }

    private func connectedPair(_ rig: Rig) async throws -> MachineHandle {
      let handle = try await pair(rig)
      try await phoneWait("the paired machine did not connect") { handle.client.connected }
      return handle
    }

    /// The pairing the person allowed at the engine, still being finished by the computer.
    /// `beforeAllowing` runs while the pairing waits for that person.
    private func approvedPairing(
      _ rig: Rig, beforeAllowing: (_ engineId: String) -> Void = { _ in }
    ) async throws -> Task<MachineHandle, any Error> {
      rig.host.beginPairing()
      try await phoneWait { rig.host.pairCode != nil }
      let uri = try #require(rig.host.pairCode?.uri)
      let session = PairingSession()
      let registry = rig.registry
      let adding = Task {
        try await registry.addPaired(
          name: "Box", link: uri, session: session, deviceName: "Test Mac")
      }
      try await phoneWait { rig.host.pairRequests.count == 1 }
      let request = try #require(rig.host.pairRequests.first)
      // The computer says what it is, and the engine repeats it on the approval.
      #expect(request.deviceKind == .computer)
      #expect(
        PairingCopy.allowQuestion(request.deviceName, kind: request.deviceKind)
          == "Allow access for the computer \u{201C}Test Mac\u{201D}?")
      beforeAllowing(try PairingLink(uri).engineId)
      rig.host.decidePairing(request, approve: true)
      return adding
    }

    /// The pairing ends in `refusal`: nothing of the machine is kept, its device is revoked at the
    /// engine, and the person is told `why`, with what undoing the pairing left behind.
    private func expectUndone(
      _ adding: Task<MachineHandle, any Error>, in rig: Rig,
      refusal: (Removal) -> MachineError, why: String
    ) async throws {
      await #expect(throws: refusal(.removed)) { _ = try await adding.value }
      #expect(refusal(.removed).localizedDescription == why)
      #expect(
        refusal(.stillListed).localizedDescription
          == why + " " + ClientPolicy.machineRemoveStillListed)
      #expect(rig.vault.count == 0 && rig.registry.handles.isEmpty)
      try await phoneWait("the device was not revoked at the engine") {
        rig.host.devices.allSatisfy(\.revoked)
      }
    }

    @Test func aMachineThatCannotBeSavedIsNotKeptAndItsDeviceIsRevoked() async throws {
      let rig = try await start()
      defer { stop(rig) }
      rig.store.failing = true
      try await expectUndone(
        try await approvedPairing(rig), in: rig, refusal: MachineError.notSaved,
        why: ClientPolicy.machineNotSaved)
    }

    @Test func anEngineThatTurnsOutToBeThisComputersOwnIsNotKeptAndItsDeviceIsRevoked()
      async throws
    {
      let rig = try await start()
      defer { stop(rig) }
      // The local engine first connects while the person at the machine is still deciding.
      let adding = try await approvedPairing(rig) { engineId in
        #expect(rig.registry.local.identityGate?(engineId) == .admitted)
      }
      try await expectUndone(
        adding, in: rig, refusal: MachineError.alreadyHere, why: ClientPolicy.machineSameEngine)
    }

    @Test func aComputerPairsKeepsItsCredentialUnderTheMachineAndRemovesItself() async throws {
      let rig = try await start()
      defer { stop(rig) }
      let handle = try await pair(rig)
      #expect(handle.machine.route == .paired && rig.vault.count == 1)
      try await phoneWait("the paired machine did not connect") { handle.client.connected }
      #expect(handle.status.state == .connected && handle.client.route == .paired)
      #expect(handle.client.remote.isRemote && handle.client.webHost == nil)
      try await phoneWait { rig.host.devices.count == 1 }
      #expect(rig.host.devices.first?.kind == .computer)
      let removal = try await rig.registry.remove(handle.id)
      #expect(removal == .removed)
      #expect(rig.vault.count == 0 && rig.registry.handles.isEmpty)
      // The engine closes the device's connection inside `device.revoke`: the answer is a reply or
      // a disconnect, and either way the device is gone from the engine's list.
      try await phoneWait("this computer stayed in the engine's list") { rig.host.devices.isEmpty }
    }

    @Test func aMachineThatCannotBeReachedIsForgottenAndSaysThatTheDeviceStaysListed()
      async throws
    {
      var rig = try await start()
      defer { stop(rig) }
      let handle = try await pair(rig)
      try await phoneWait("the paired machine did not connect") { handle.client.connected }
      rig.engine?.terminate()
      rig.engine?.waitUntilExit()
      rig.engine = nil
      try await phoneWait("the lost engine was not noticed") { !handle.client.connected }
      rig.registry.revokeWait = .milliseconds(300)
      let removal = try await rig.registry.remove(handle.id)
      #expect(removal == .stillListed)
      #expect(removal.text == ClientPolicy.machineRemoveStillListed)
      #expect(rig.vault.count == 0 && rig.registry.handles.isEmpty)
    }

    @Test func anUninstallTakesThisComputerOffAPairedMachineThatAnswers() async throws {
      let rig = try await start()
      defer { stop(rig) }
      let handle = try await connectedPair(rig)
      await rig.registry.leavePairedMachines(within: .seconds(600))
      #expect(rig.vault.count == 0 && rig.registry.handles.isEmpty)
      // Off the saved list too, so the command line does not name it as still listing us.
      #expect(try rig.store.load().isEmpty)
      try await phoneWait("this computer stayed in the engine's list") { rig.host.devices.isEmpty }
    }

    @Test func aQuestionStillOpenAtTheLimitIsNotWaitedFor() async {
      // Ends only after the call has returned: a call that waited for it would never return.
      let (silence, over) = AsyncStream.makeStream(of: Void.self)
      let question: @MainActor @Sendable () async -> Void = { for await _ in silence {} }
      let answers = await MachineRegistry.answers(to: [question], within: .milliseconds(300))
      over.finish()
      #expect(answers.isEmpty)
    }

    @Test func anUninstallDoesNotWaitForAPairedMachineThatIsSilent() async throws {
      let rig = try await start()
      defer { stop(rig) }
      let handle = try await connectedPair(rig)
      // The engine still holds the connection and answers nothing: this test's own process.
      let engine = try #require(rig.engine?.processIdentifier)
      #expect(kill(engine, SIGSTOP) == 0)
      defer { kill(engine, SIGCONT) }
      await rig.registry.leavePairedMachines(within: .milliseconds(300))
      #expect(rig.vault.count == 1 && rig.registry.handles.map(\.id) == [handle.id])
      #expect(try rig.store.load().map(\.id) == [handle.id])
    }

    @Test func aMachineThatRevokedThisComputerIsShownAsRevokedAndNotAskedForADay() async throws {
      let rig = try await start()
      defer { stop(rig) }
      let handle = try await pair(rig)
      try await phoneWait("the paired machine did not connect") { handle.client.connected }
      // A Mac engine does not ask for a code and records no node: there is nothing to warn of
      // until an engine offers it.
      #expect(handle.removalNotes.isEmpty)
      handle.client.engineCapabilities.insert(EngineCapability.pairing_code.rawValue)
      #expect(handle.removalNotes == [ClientPolicy.machineRemoveWaitsADay])
      try await phoneWait { rig.host.devices.count == 1 }
      let device = try #require(rig.host.devices.first)
      rig.host.revokeDevice(device.deviceId)
      try await phoneWait("the revocation did not reach the machine") {
        handle.status.state == .revoked
      }
      #expect(handle.status.text == ClientPolicy.machineRevoked)
      #expect(!handle.status.canTryAgain)
      // Its own refusal says the device is gone already: nothing is left listed there.
      #expect(try await rig.registry.remove(handle.id) == .removed)
      #expect(rig.vault.count == 0)
    }

    @Test func eachKindOfDeviceIsSaidOnTheQuestionAndAFullControlLineBelowIt() {
      #expect(PairingCopy.allowQuestion("Ana's iPhone") == "Allow \u{201C}Ana's iPhone\u{201D}?")
      #expect(PairingCopy.withKind(.computer, "ab12") == "computer \u{B7} ab12")
      #expect(PairingCopy.withKind(.computer, "") == "computer")
      #expect(PairingCopy.withKind(.computer, nil) == "computer")
      #expect(PairingCopy.withKind(nil, "ab12") == "ab12")
      #expect(PairingCopy.withKind(.unknown("watch"), "") == "")
      #expect(
        PairingCopy.allowQuestion("Pad", kind: .tablet)
          == "Allow access for the tablet \u{201C}Pad\u{201D}?")
      #expect(PairingCopy.kindWord(.unknown("watch")) == nil)
      #expect(DeviceKind.thisDevice == .computer)
      #expect(PairingSession().sentKind == "computer")
      #expect(PairingSession(deviceKind: .tablet).sentKind == "tablet")
      // A kind no engine knows, or none, is no field.
      #expect(PairingSession(deviceKind: .unknown("watch")).sentKind == nil)
      #expect(PairingSession(deviceKind: nil).sentKind == nil)
    }
  }
#endif
