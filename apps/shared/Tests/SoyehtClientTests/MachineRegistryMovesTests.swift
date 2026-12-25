#if os(macOS)
  import Foundation
  import Observation
  import SoyehtProtocol
  import Testing
  import os

  @testable import SoyehtClient

  /// The machines a window hands to a move (contract 26, section 10.2): the one in view is where it
  /// starts, and the others are where it can go.
  @MainActor @Suite struct TheMachinesOfAMove {
    private static let move = EngineCapability.session_move.rawValue

    /// A registry with a paired machine for each `(id, name, engine id)`, and the engine of this
    /// computer connected as `e0`, with an agent pane `p`.
    private func registry(_ machines: [(String, String, String)] = []) throws -> MachineRegistry {
      let (store, vault) = (MemoryStore(), MemoryVault())
      try store.save(
        machines.map { SavedMachine(id: $0.0, name: $0.1, route: .paired, engineId: $0.2) })
      for (id, _, engineId) in machines {
        try vault.save(savedAccess(engineId: engineId), machineId: id)
      }
      let greeting = Greeting.line + (try Greeting.challenge(engineId: "e9"))
      let registry = MachineRegistry(
        local: EngineClient(socket: ""), store: store,
        launcher: ScriptedLauncher([{ ScriptedPipe(output: [greeting], ends: false) }]),
        vault: vault)
      #expect(registry.local.identityGate?("e0") == .admitted)
      greet(registry.local, name: "Studio")
      registry.local.acceptPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .agent))
      return registry
    }

    /// What `recordWelcome` keeps of an engine that answered.
    private func greet(_ client: EngineClient, name: String?, offering: Set<String> = [move]) {
      client.connected = true
      client.machineName = name
      (client.engineCapabilities, client.lastOffered) = (offering, offering)
    }

    /// Runs `read` and counts the changes, one at most, that ask for it again.
    private func observing(_ read: () -> Void) -> Counter {
      let counter = Counter()
      withObservationTracking(read) { counter.count.withLock { $0 += 1 } }
      return counter
    }

    /// Why "Move to…" is dimmed for the pane, as the menu says it.
    private func reason(_ client: EngineClient) -> String? {
      guard case .disabled(let reason) = MoveSheetEntry.menu(for: "p", in: client) else {
        return nil
      }
      return reason ?? "no reason"
    }

    private func sheet(_ client: EngineClient) -> [String]? {
      MoveSheetEntry.model(for: "p", in: client)?.sheet.candidates.map(\.name)
    }

    @Test func withNoOtherMachineNothingIsOfferedAndTheWordsStillNameThisComputer() throws {
      let registry = try registry()
      let local = registry.local
      #expect(reason(local) == ClientPolicy.moveNoComputers && sheet(local) == nil)
      #expect(local.moveRoute?()?.targets.isEmpty == true)
      #expect(local.moveRoute?()?.here == "Studio")
      // The other computer keeps the name, so there it is not "this computer".
      local.machineName = nil
      #expect(local.moveRoute?()?.here == ClientPolicy.moveThisComputer)
      #expect(local.moveRoute?()?.source.peer.name == ClientPolicy.moveAnotherComputer)
    }

    @Test func aMachineThatHasAnsweredIsOfferedByItsNameUntilThePaneCannotMove() throws {
      let registry = try registry([("m1", "Linux box", "e1")])
      let (local, box) = (registry.local, try #require(registry.handles.first).client)
      #expect(reason(local)?.hasPrefix("Linux box is not answering.") == true)
      greet(box, name: "box", offering: [])
      #expect(reason(local)?.hasPrefix("Linux box runs a version of Soyeht") == true)
      greet(box, name: "box")
      #expect(sheet(local) == ["Linux box"], "the name the person gave it")
      #expect(reason(local) == nil)
      greet(local, name: "Studio", offering: [])
      #expect(reason(local)?.hasPrefix("Studio runs a version of Soyeht") == true)
      greet(local, name: "Studio")
      // One that drops stays: the sheet says it did not answer, and its open moves are decided.
      box.disconnect()
      #expect(sheet(local) == ["Linux box"])
      var pane = PaneLayoutFixture.pane("p", workspace: "w", mode: .agent)
      let peer = MovePeer(engineId: "e1", name: "Linux box")
      pane.move = PaneMove(moveId: "m", state: .committed, peer: peer)
      local.acceptPane(pane)
      #expect(sheet(local) == nil, "the record of a session that moved")
      #expect(reason(local) == "This session already moved to Linux box.")
      local.acceptPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .agent))
      local.openMoves.apply(
        MoveUpdatedEvent(
          eventId: "1", at: "", moveId: "m", side: .source, state: .prepared, paneId: "p"))
      #expect(sheet(local) == nil && reason(local) == ClientPolicy.moveRefusalAlreadyMoving)
      local.openMoves = MoveOpenMoves()
      local.connected = false
      #expect(sheet(local) == nil && reason(local) == "no reason")
    }

    @Test func aMachineAddedWhileTheWindowIsOpenIsOfferedWithoutOpeningItAgain() async throws {
      let registry = try registry()
      let local = registry.local
      func asksAgain() -> Counter {
        observing { #expect(reason(local) != nil) }
      }
      let added = asksAgain()
      let handle = try registry.add(name: "Linux box", target: "ana@box")
      defer { registry.stop() }
      #expect(added.count.withLock { $0 } == 1)
      let answered = asksAgain()
      #expect(await settles(within: 3000) { handle.machine.engineId == "e9" })
      #expect(answered.count.withLock { $0 } == 1)
      let greeted = asksAgain()
      greet(handle.client, name: "box")
      #expect(greeted.count.withLock { $0 } == 1)
      #expect(sheet(local) == ["Linux box"])
    }

    /// Every agent pane is drawn with these, and a window may hold dozens.
    @Test func anAgentPaneWithNoMoveIsNotDrawnAgainWhenAMachineAnswers() throws {
      let registry = try registry([("m1", "Linux box", "e1")])
      defer { registry.stop() }
      let local = registry.local
      func drawn() -> Counter {
        observing {
          _ = MoveSheetEntry.record(for: "p", in: local)
          _ = MoveSheetEntry.arrival(for: "p", in: local)
          _ = MoveSheetEntry.banner(for: "p", in: local)
        }
      }
      /// A machine is added, one answers, and the engine of this computer says its id again.
      func machinesChange(adding name: String) throws {
        try registry.add(name: name, target: "ana@box")
        greet(registry.handles[0].client, name: "box")
        #expect(local.identityGate?("e0") == .admitted)
      }
      let ordinary = drawn()
      try machinesChange(adding: "one")
      #expect(ordinary.count.withLock { $0 } == 0)
      local.openMoves.apply(
        MoveUpdatedEvent(
          eventId: "1", at: "", moveId: "m", side: .source, state: .prepared, paneId: "p"))
      let moving = drawn()
      try machinesChange(adding: "two")
      #expect(moving.count.withLock { $0 } == 1, "its banner has Finish by what the window reaches")
    }

    @Test func theMachineInViewIsWhereTheMoveStartsAndThisComputerIsOneOfTheOthers() throws {
      let registry = try registry([("m1", "Linux box", "e1"), ("m2", "Laptop", "e2")])
      let box = registry.handles[0].client
      for handle in registry.handles { greet(handle.client, name: "host") }
      box.acceptPane(PaneLayoutFixture.pane("p", workspace: "w", mode: .agent))
      let route = try #require(box.moveRoute?())
      #expect(route.here == "Linux box" && route.source.peer.engineId == "e1")
      #expect(route.targets.map(\.engineId) == ["e0", "e2"])
      #expect(route.targets.map(\.party.peer.name) == ["Studio", "Laptop"])
      #expect(sheet(box) == ["Studio", "Laptop"])
      #expect(MoveSheetEntry.model(for: "p", in: box)?.sheet.source == "Linux box")
    }

    @Test func finishAsksTheMachineTheBannerFoundAndTheOneInView() async throws {
      let registry = try registry([("m0", "Laptop", "e2"), ("m1", "Linux box", "e1")])
      let local = registry.local
      let peer = MovePeer(engineId: "e1", name: "box")
      // The machine has not answered since the window opened: the move is still offered.
      local.openMoves.apply(
        MoveUpdatedEvent(
          eventId: "1", at: "", moveId: "m", side: .source, state: .prepared, paneId: "p",
          peer: peer))
      let banner = try #require(MoveSheetEntry.banner(for: "p", in: local))
      #expect(banner.actions.contains(.finish))
      var asked: [String] = []
      func answer(_ client: EngineClient, _ name: String, _ side: MoveSide, _ state: MoveState)
        throws
      {
        let status = try JsonValue.encoded(
          MoveStatusResult(moves: [
            MoveInfo(moveId: "m", side: side, state: state, paneId: "p", commitSeq: "4")
          ]))
        client.requestStub = { method, _ in
          asked.append("\(name) \(method.rawValue)")
          return status
        }
      }
      try answer(local, "here", .source, .committed)
      try answer(registry.handles[0].client, "laptop", .target, .started)
      try answer(registry.handles[1].client, "box", .target, .started)
      let model = try #require(MoveSheetEntry.reopening(banner.move, doing: .finish, in: local))
      #expect(model.sheet.candidate?.name == "Linux box")
      try await until {
        if case .ended(.moved) = model.sheet.stage { true } else { false }
      }
      let status = RequestMethod.moveStatus.rawValue
      #expect(Set(asked) == ["here \(status)", "box \(status)"])
    }

    @Test func everySharedCaseOfARemovalAsksOrRefusesAsItSays() throws {
      let answers: [String: MachineRemoval] = [
        "ask": .asks, "askWithWarning": .asksAboutTheMove, "refuse": .refuses,
      ]
      let cases = ContractVector.cases(try ContractVector.load("machine-remove"), "cases")
      #expect(cases.count >= 9)
      for item in cases {
        let state = try ContractVector.machineState(item["machine"].string ?? "")
        let shown = MachineRemoval.of(state, moveOpen: try #require(item["moveOpen"].bool))
        #expect(shown == answers[item["expected"].string ?? ""], "\(item["name"].string ?? "")")
      }
    }

    /// A machine reached by `ssh`, with this computer and the machine `m2` beside it.
    private func moving() async throws -> (MachineRegistry, MachineHandle) {
      let registry = try registry([("m2", "Laptop", "e2")])
      let handle = try registry.add(name: "Linux box", target: "ana@box")
      #expect(await settles(within: 3000) { handle.machine.engineId == "e9" })
      return (registry, handle)
    }

    private func tell(
      _ client: EngineClient, _ side: MoveSide, _ state: MoveState, peer: String
    ) {
      client.openMoves.apply(
        MoveUpdatedEvent(
          eventId: "1", at: "", moveId: "m", side: side, state: state, paneId: "p",
          peer: MovePeer(engineId: peer, name: "other")))
    }

    @Test func anyMoveThatStartsThereKeepsAMachineAndOneThatEndsThereDoesNot() async throws {
      let (registry, handle) = try await moving()
      defer { registry.stop() }
      greet(handle.client, name: "box")
      #expect(registry.removal(of: handle.id) == .asks)
      for state in [MoveState.preparing, .prepared, .committing] {
        tell(handle.client, .source, state, peer: "e2")
        #expect(registry.removal(of: handle.id) == .refuses, "\(state)")
        #expect(registry.removal(of: "m2") == .asks)
      }
      tell(handle.client, .source, .prepared, peer: "e7")
      #expect(registry.removal(of: handle.id) == .refuses, "e7 is not in the window")
      handle.client.disconnect()
      #expect(registry.removal(of: handle.id) == .asksAboutTheMove)
      greet(handle.client, name: "box")
      tell(handle.client, .target, .arrived, peer: "e2")
      #expect(registry.removal(of: handle.id) == .asks, "the move ends there")
    }

    @Test func aMachineThatAnswersIsKeptAndOneThatIsAwayGoesOnlyWhenThePersonSaysSo() async throws {
      let (registry, handle) = try await moving()
      defer { registry.stop() }
      let (box, id) = (handle.client, handle.id)
      greet(box, name: "box")
      tell(box, .source, .prepared, peer: "e0")
      for leaving in [false, true] {
        await #expect(throws: MachineError.moveOpen) {
          try await registry.remove(id, leavingMoveOpen: leaving)
        }
      }
      #expect(MachineError.moveOpen.localizedDescription == ClientPolicy.machineRemoveMoveOpen)
      box.disconnect()
      #expect(registry.removal(of: id).note == ClientPolicy.machineRemoveMoveAway)
      await #expect(throws: MachineError.moveOpen) { try await registry.remove(id) }
      #expect(registry.handles.map(\.id) == ["m2", id])
      try await registry.remove(id, leavingMoveOpen: true)
      #expect(registry.handles.map(\.id) == ["m2"])
    }

    @Test func aMachineThatComesBackBetweenTheQuestionAndThePressIsKept() async throws {
      let (registry, handle) = try await moving()
      defer { registry.stop() }
      greet(handle.client, name: "box")
      tell(handle.client, .source, .prepared, peer: "e0")
      handle.client.disconnect()
      #expect(registry.removal(of: handle.id) == .asksAboutTheMove, "what the question said")
      greet(handle.client, name: "box")
      await #expect(throws: MachineError.moveOpen) {
        try await registry.remove(handle.id, leavingMoveOpen: true)
      }
      #expect(registry.handles.map(\.id) == ["m2", handle.id])
    }

    /// The machine is asked to revoke this computer, and a move opens there before it answers.
    @Test func aMoveThatOpensWhileAPairedMachineIsAskedKeepsItUnlessItRevokedThisComputer()
      async throws
    {
      for revokes in [false, true] {
        let registry = try registry([("m1", "Linux box", "e1")])
        defer { registry.stop() }
        let box = try #require(registry.handles.first).client
        greet(box, name: "box")
        var asked: [RequestMethod] = []
        box.requestStub = { method, _ in
          asked.append(method)
          self.tell(box, .source, .preparing, peer: "e0")
          guard revokes else { throw ClientFailure.requestTimeout(method.rawValue) }
          return .object([:])
        }
        if revokes {
          #expect(try await registry.remove("m1") == .removed)
        } else {
          await #expect(throws: MachineError.moveOpen) { try await registry.remove("m1") }
        }
        #expect(asked == [.deviceRevoke])
        #expect(registry.handles.map(\.id) == (revokes ? [] : ["m1"]))
      }
    }

    @Test func aMachineThatCanDecideNothingAnyMoreIsRemovedAsAnyOther() async throws {
      for problem in [
        ClientFailure.route(.revoked), .engine(.changed(engineId: "e8")),
      ] {
        let (registry, handle) = try await moving()
        defer { registry.stop() }
        tell(handle.client, .source, .prepared, peer: "e0")
        handle.client.endRoute(with: problem)
        #expect(registry.removal(of: handle.id) == .asks)
        try await registry.remove(handle.id)
        #expect(registry.handles.map(\.id) == ["m2"])
      }
    }

    @Test func aMachineThatHasNotAnsweredDidNotAnswerAndIsNotTooOld() async throws {
      let registry = try registry([("m1", "Linux box", "e1")])
      registry.local.requestStub = { _, _ in throw ClientFailure.disconnected }
      let route = try #require(registry.local.moveRoute?())
      func check() async -> MoveCheck {
        await MoveCarrier(
          source: route.source, target: route.targets[0].party, time: MoveSystemTime(),
          report: { _, _ in }
        ).check(paneId: "p")
      }
      guard case .stopped(.stopped(_, tryAgain: true)) = await check() else {
        Issue.record("it was not asked")
        return
      }
      // The route in hand reads what the engine says once it does.
      greet(registry.handles[0].client, name: "box", offering: [])
      guard case .stopped(.refused(let refused)) = await check() else {
        Issue.record("an engine without the capability was asked")
        return
      }
      #expect(refused.findings.map(\.reason) == [.engine_too_old])
    }
  }

  private final class Counter: Sendable {
    let count = OSAllocatedUnfairLock(initialState: 0)
  }
#endif
