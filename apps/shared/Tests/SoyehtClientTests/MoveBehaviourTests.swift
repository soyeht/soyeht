import Foundation
import SoyehtProtocol
import Testing
import os

@testable import SoyehtClient

/// What the vector cannot say: how many parts are in flight, what the person is told while it runs,
/// what each request carries, how a force meets a run, and the inbox a connection feeds. They are
/// the cases of `src/move/tests/behaviour.rs` of the Windows and Linux app.

private func scenario() throws -> JsonValue {
  try ContractVector.load("move")["carrier"]["scenario"]
}

private func makeRig(_ config: String = "{}") throws -> (MoveRig, JsonValue) {
  let scenario = try scenario()
  return (MoveRig(scenario: scenario, testCase: json(config)), scenario)
}

func sent(_ rig: MoveRig, _ label: String) -> [JsonValue] {
  rig.world.sent.withLock { $0 }.filter { $0.label == label }.map(\.params)
}

private func calls(_ rig: MoveRig, containing text: String) -> Int {
  rig.world.log.withLock { $0 }.filter { $0.call.contains(text) }.count
}

/// What the person was told, in order.
private final class Told: Sendable {
  let reports = OSAllocatedUnfairLock(initialState: [MoveReport]())
  var callback: @Sendable (MoveReport) -> Void {
    { [reports] report in reports.withLock { $0.append(report) } }
  }
}

/// An engine a move never copies anything with.
private protocol PartlessMachine: MoveMachine {}

extension PartlessMachine {
  var capabilities: [String]? { ["session-move"] }
  func upload(_ method: RequestMethod, _ params: JsonValue, bytes: Data) async throws -> JsonValue {
    throw MoveMachineFailure.invalid("unexpected")
  }
  func download(_ method: RequestMethod, _ params: JsonValue) async throws -> (JsonValue, Data) {
    throw MoveMachineFailure.invalid("unexpected")
  }
  func preparedManifest(moveId: String) -> MoveManifest? { nil }
}

@Suite("The carrier's behaviour the vector cannot say")
struct MoveBehaviourTests {
  @Test("no more parts are in flight than the policy allows, and that many are")
  func partsInFlight() async throws {
    let (rig, scenario) = try makeRig()
    rig.world.readTakes.withLock { $0 = .milliseconds(40) }
    let outcome = await act(moveCarrier(rig), rig, scenario, "run")
    #expect(outcome["kind"].string == "moved")
    #expect(rig.world.counters.withLock { $0.mostInFlight } == Int(ClientPolicy.movePartsInFlight))
  }

  @Test("a cancel ends the parts in flight at once")
  func cancelEndsTheParts() async throws {
    let (rig, scenario) = try makeRig()
    rig.world.readTakes.withLock { $0 = .seconds(3600) }
    let control = MoveControl()
    let choice = moveChoice(scenario)
    let run = Task { await moveCarrier(rig).run(control, choice) }
    while rig.world.counters.withLock({ $0.inFlight }) < Int(ClientPolicy.movePartsInFlight) {
      await Task.yield()
    }
    control.cancel()
    guard case .stopped = await run.value else {
      Issue.record("the run did not stop")
      return
    }
    #expect(calls(rig, containing: "move.part.get") == Int(ClientPolicy.movePartsInFlight))
  }

  @Test("a part that fails for good ends the other part in flight at once")
  func failureEndsTheOtherPart() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"faults": [{"on": "source move.part.get git 0", "do": "gone", "times": 1}]}
      """)
    rig.world.readTakes.withLock { $0 = .seconds(3600) }
    let outcome = await act(moveCarrier(rig), rig, scenario, "run")
    #expect(outcome["kind"].string != "moved")
    #expect(calls(rig, containing: "move.part.get") <= Int(ClientPolicy.movePartsInFlight))
  }

  @Test("a part is tried again as often as the policy allows and no more")
  func retries() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"faults": [{"on": "target move.part.put transcript 0", "do": "disconnect", "times": 99}]}
      """)
    let outcome = await act(moveCarrier(rig), rig, scenario, "run")
    #expect(outcome["at"].string == "copying")
    let tries = calls(rig, containing: "target move.part.put transcript 0")
    #expect(tries == Int(ClientPolicy.movePartRetries) + 1)
    // Between them it left the connection the time to come back, without pausing after the last.
    let expected =
      UInt64((1 << ClientPolicy.movePartRetries) - 1) * UInt64(ClientPolicy.reconnectDelayMs)
    #expect(rig.world.clock.withLock { $0 } == expected)
  }

  @Test("each end is told who the other is and what the person chose")
  func parameters() async throws {
    let (rig, scenario) = try makeRig()
    _ = await act(moveCarrier(rig), rig, scenario, "run")
    #expect(sent(rig, "source move.prepare")[0]["peer"]["name"].string == "server")
    #expect(sent(rig, "target move.receive")[0]["peer"]["name"].string == "laptop")
    #expect(sent(rig, "target move.materialize")[0]["trustWorktree"].bool == true)
    let start = sent(rig, "target move.start")[0]
    #expect(start["commitSeq"].string == "7")
    #expect(start["continue"].bool == true)
    let received = sent(rig, "target move.receive")[0]
    #expect(received["manifest"]["moveId"].string == "move-1")
    #expect(received["workspaceId"].string == "workspace-target")
  }

  @Test("a step that is sent again carries the same key")
  func sameKey() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"faults": [{"on": "source move.commit", "do": "disconnect", "times": 2}]}
      """)
    _ = await act(moveCarrier(rig), rig, scenario, "run")
    let keys = sent(rig, "source move.commit").map { $0["idempotencyKey"].string }
    #expect(keys.count == 3)
    #expect(keys.allSatisfy { $0 == "move-1.commit" }, "\(keys)")
  }

  @Test("the person is told each phase, the bytes and an engine that does not answer")
  func reports() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"faults": [{"on": "source move.commit", "do": "disconnect", "times": 1}]}
      """)
    let told = Told()
    _ = await act(moveCarrier(rig, report: told.callback), rig, scenario, "run")
    let reports = told.reports.withLock { $0 }
    let phases = reports.compactMap { report -> MovePhase? in
      if case .phase(let phase) = report { phase } else { nil }
    }
    #expect(phases == [.packing, .sending, .unpacking, .starting])
    let last = reports.reversed().compactMap { report -> (UInt64, UInt64)? in
      if case .sent(let done, let total) = report { (done, total) } else { nil }
    }.first
    #expect(last.map { $0.0 >= $0.1 } == true)
    #expect(reports.contains(.unreachable(.source)))
    #expect(reports.contains(.reached(.source)))
    // When the person asks to stop a running turn, stopping is reported first.
    let (stoppingRig, stoppingScenario) = try makeRig()
    let stoppingTold = Told()
    var choice = moveChoice(stoppingScenario)
    choice.stopTurn = true
    _ = await moveCarrier(stoppingRig, report: stoppingTold.callback).run(MoveControl(), choice)
    let stoppingPhases = stoppingTold.reports.withLock { $0 }.compactMap { report -> MovePhase? in
      if case .phase(let phase) = report { phase } else { nil }
    }
    #expect(stoppingPhases == [.stopping, .packing, .sending, .unpacking, .starting])
  }

  @Test("the person is told what a cancel waits for, at each busy answer, and when it is over")
  func waitingReports() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"start": {"source": "committing", "target": "arrived"},
       "faults": [{"on": "source move.cancel", "do": "busy", "times": 2}]}
      """)
    let told = Told()
    let outcome = await act(moveCarrier(rig, report: told.callback), rig, scenario, "cancel")
    #expect(outcome["kind"].string == "stopped")
    let reports = told.reports.withLock { $0 }
    #expect(reports.filter { $0 == .waiting(.source) }.count == 2)
    #expect(reports.last == .reached(.source))
  }

  @Test("a move whose parts were all copied goes straight to the arrival")
  func allCopied() async throws {
    let (rig, scenario) = try makeRig(
      """
      {"start": {"source": "prepared", "target": "receiving",
                 "held": ["git 0", "git 1", "git 2", "transcript 0"]}}
      """)
    let outcome = await act(moveCarrier(rig), rig, scenario, "finish")
    #expect(outcome["kind"].string == "moved")
    #expect(calls(rig, containing: "move.part") == 0)
  }

  @Test("a force made while the run starts the target stops the run, and the target never starts")
  func forceDuringStart() async throws {
    // The target does not answer the start, and says nothing of the move when asked.
    let (rig, scenario) = try makeRig(
      """
      {"faults": [
        {"on": "target move.start", "do": "disconnect", "times": 2},
        {"on": "target move.status", "do": "gone", "times": 99}]}
      """)
    let carrier = moveCarrier(rig)
    let choice = moveChoice(scenario)
    // The run is held where it first asks the silent target where the move is, so the force comes
    // while it loops.
    let gate = MoveGate()
    rig.world.holds.withLock { $0["target move.status"] = gate }
    let run = Task { await carrier.run(MoveControl(), choice) }
    await gate.untilHeld()
    // The source's lease runs out, on its own clock.
    rig.world.clock.withLock { $0 += 300_000 }
    let forced = await carrier.finish(
      MoveControl(), moveId: "move-1", choice: choice, decision: .force)
    await gate.release()
    let ended = await run.value
    guard case .stopped(.forced, false) = forced else {
      Issue.record("the force ended as \(forced)")
      return
    }
    guard case .stopped(.forced, false) = ended else {
      Issue.record("the run ended as \(ended)")
      return
    }
    #expect(calls(rig, containing: "target move.start") == 1, "the run sent the start again")
    #expect(rig.target.state.withLock { $0.state } != .started)
    #expect(rig.source.state.withLock { $0.state } == .released)
  }

  @Test("a target that regresses from starting to arrived retries once with a new key then pauses")
  func startRegressionRetriesOnceWithNewKey() async throws {
    final class RegressingTarget: PartlessMachine {
      let keys = OSAllocatedUnfairLock(initialState: [String]())
      func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
        switch method {
        case .moveStart:
          if let key = params["idempotencyKey"].string { keys.withLock { $0.append(key) } }
          return json("{\"state\": \"starting\"}")
        case .moveStatus:
          return json(
            "{\"moves\": [{\"moveId\": \"move-1\", \"side\": \"target\", \"state\": \"arrived\"}]}"
          )
        default: throw MoveMachineFailure.invalid("unexpected \(method)")
        }
      }
      func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent? { nil }
    }

    let (rig, scenario) = try makeRig("{\"start\": {\"source\": \"committed\"}}")
    let target = RegressingTarget()
    let carrier = MoveCarrier(
      source: MoveParty(
        machine: rig.source, peer: MovePeer(engineId: "e-source", name: "laptop")),
      target: MoveParty(
        machine: target, peer: MovePeer(engineId: "e-target", name: "server")),
      time: MoveClock(world: rig.world)
    ) { _ in }
    let outcome = await carrier.finish(
      MoveControl(), moveId: "move-1", choice: moveChoice(scenario), decision: .finish)
    guard case .paused(.nowhere) = outcome else {
      Issue.record("expected paused(.nowhere), got \(outcome)")
      return
    }
    let keys = target.keys.withLock { $0 }
    #expect(keys.count == 2, "expected one retry of move.start: \(keys)")
    #expect(keys[0] != keys[1], "second start must use a new key")
  }
}

private func update(_ moveId: String, _ state: String, _ id: Int = 1) -> JsonValue {
  json(
    """
    {"eventId": "\(id)", "at": "t", "moveId": "\(moveId)", "side": "source", "state": "\(state)"}
    """)
}

@Suite("The inbox of a connection's move updates")
struct MoveInboxTests {
  /// Waits, for at most ten seconds, until a call is parked on its continuation, so that an update
  /// accepted next always finds it waiting.
  private func parked(on inbox: MoveInbox) async throws {
    var tries = 0
    while inbox.waitingCount == 0 && tries < 2000 {
      try await Task.sleep(for: .milliseconds(5))
      tries += 1
    }
    #expect(inbox.waitingCount > 0)
  }

  @Test("it keeps the updates of each move in order and the manifest of a prepared one")
  func order() async throws {
    let inbox = MoveInbox()
    inbox.accept(.moveUpdated, update("a", "preparing"))
    inbox.accept(.moveUpdated, update("b", "preparing"))
    inbox.accept(.moveUpdated, update("a", "prepared"))
    // Another event, and one this build cannot read, are not kept.
    inbox.accept(.moveProgress, update("a", "released"))
    inbox.accept(.moveUpdated, json("{\"moveId\": \"a\"}"))
    var states: [MoveState] = []
    for _ in 0..<10 {
      guard let next = await inbox.next(moveId: "a", within: .zero) else { break }
      states.append(next.state)
    }
    #expect(states == [.preparing, .prepared])
    #expect(await inbox.next(moveId: "b", within: .zero) != nil)
    #expect(inbox.manifest(moveId: "a") == nil)
  }

  @Test("it drops the oldest updates past what it holds")
  func bounded() async {
    let inbox = MoveInbox()
    for sequence in 0..<100 { inbox.accept(.moveUpdated, update("a", "preparing", sequence)) }
    var held = 0
    for _ in 0..<200 {
      guard await inbox.next(moveId: "a", within: .zero) != nil else { break }
      held += 1
    }
    #expect(held > 0 && held < 100)
  }

  @Test("an update that comes while a call waits for it wakes that call")
  func wakeBeforeTheTimeout() async throws {
    let inbox = MoveInbox()
    let waiting = Task { await inbox.next(moveId: "a", within: .seconds(30)) }
    try await parked(on: inbox)
    inbox.accept(.moveUpdated, update("a", "prepared"))
    let woken = await waiting.value
    #expect(woken?.state == .prepared)
    // Nothing is left unread, and the wake did not leave a second one to come.
    #expect(await inbox.next(moveId: "a", within: .zero) == nil)
  }

  @Test("a call that nothing wakes gets nil at its timeout, and a later update is kept")
  func timeout() async throws {
    let inbox = MoveInbox()
    let started = ContinuousClock.now
    let none = await inbox.next(moveId: "a", within: .milliseconds(80))
    #expect(none == nil)
    #expect(ContinuousClock.now - started >= .milliseconds(80))
    inbox.accept(.moveUpdated, update("a", "prepared"))
    #expect(await inbox.next(moveId: "a", within: .zero)?.state == .prepared)
  }

  @Test("a wake and its timeout meet and the call is resumed once")
  func noDoubleResume() async throws {
    let inbox = MoveInbox()
    let waiting = Task { await inbox.next(moveId: "a", within: .milliseconds(400)) }
    try await parked(on: inbox)
    inbox.accept(.moveUpdated, update("a", "prepared"))
    #expect(await waiting.value?.state == .prepared)
    // The timer of the call that was woken runs out now and finds nobody to resume.
    try await Task.sleep(for: .milliseconds(600))
    #expect(await inbox.next(moveId: "a", within: .zero) == nil)
  }

  @Test("an update for another move does not wake a call, which then times out")
  func otherMove() async throws {
    let inbox = MoveInbox()
    let waiting = Task { await inbox.next(moveId: "a", within: .milliseconds(400)) }
    try await parked(on: inbox)
    inbox.accept(.moveUpdated, update("b", "prepared"))
    #expect(await waiting.value == nil)
    #expect(await inbox.next(moveId: "b", within: .zero) != nil)
  }

  @Test("cancelling a waiting task wakes next immediately without losing later updates")
  func cancelWakesNext() async throws {
    let inbox = MoveInbox()
    let waiting = Task { await inbox.next(moveId: "a", within: .seconds(30)) }
    try await parked(on: inbox)
    waiting.cancel()
    #expect(await waiting.value == nil)
    #expect(inbox.waitingCount == 0)
    inbox.accept(.moveUpdated, update("a", "prepared"))
    let later = await inbox.next(moveId: "a", within: .zero)
    #expect(later?.state == .prepared)
  }

  @Test("cancelling MoveControl wakes waitFor parked on MoveInbox.next")
  func controlCancelWakesWaitFor() async throws {
    final class InboxMachine: PartlessMachine {
      let inbox = MoveInbox()
      func call(_ method: RequestMethod, _ params: JsonValue) async throws -> JsonValue {
        throw MoveMachineFailure.invalid("unexpected \(method)")
      }
      func nextUpdate(moveId: String, within: Duration) async -> MoveUpdatedEvent? {
        await inbox.next(moveId: moveId, within: .seconds(30))
      }
    }

    let machine = InboxMachine()
    let party = MoveParty(machine: machine, peer: MovePeer(engineId: "e-1", name: "mac"))
    let carrier = MoveCarrier(source: party, target: party, time: MoveSystemTime()) { _ in }
    let control = MoveControl()
    let call = MoveCall(carrier: carrier, control: control)
    let waiting = Task {
      await call.waitFor(.source, "move-1") { _ in nil as Int? }
    }
    try await parked(on: machine.inbox)
    control.cancel()
    let result = await waiting.value
    guard case .failure(.person) = result else {
      Issue.record("expected .failure(.person), got \(result)")
      return
    }
    #expect(machine.inbox.waitingCount == 0)
  }
}
