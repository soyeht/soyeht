import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The model of the sheet over the scripted engines of the move vector: what the person's choices
/// make the carriers ask, and what the carriers' answers leave on the sheet.

/// A model over the one computer of a rig.
@MainActor
private func model(over rig: MoveRig) -> MoveSheetModel {
  MoveSheetModel(
    paneId: "pane-1", harness: "Claude Code",
    source: MoveParty(
      machine: rig.source, peer: MovePeer(engineId: "engine-laptop", name: "laptop")),
    computers: [
      MoveComputer(
        engineId: "engine-server", name: "server",
        party: MoveParty(
          machine: rig.target, peer: MovePeer(engineId: "engine-server", name: "server")))
    ],
    time: MoveClock(world: rig.world))
}

/// Waits for a state the model reaches on its own, for at most a few seconds.
@MainActor
private func waitFor(_ reached: @MainActor () -> Bool) async throws {
  for _ in 0..<400 where !reached() { try await Task.sleep(for: .milliseconds(10)) }
  #expect(reached())
}

private func asked(_ rig: MoveRig) -> Int { sent(rig, "target move.target.check").count }

@Suite("The model of the sheet of Move to…")
@MainActor
struct MoveSheetModelTests {
  @Test("the model checks every computer, then moves to the chosen one")
  func moves() async throws {
    let rig = try scriptedRig("{\"target\": {\"withProject\": true}}")
    let model = model(over: rig)
    model.check()
    try await waitFor { model.sheet.chosen == 0 }
    #expect(model.sheet.canMove)
    model.move()
    try await waitFor {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.moved) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
  }

  @Test("after a push that worked the computers are asked again, not left on Checking")
  func asksAgainAfterAPush() async throws {
    let rig = try scriptedRig("{\"target\": {\"refuse\": \"too_large\"}}")
    let model = model(over: rig)
    model.check()
    try await waitFor { model.sheet.canPush }
    #expect(asked(rig) == 1)
    model.push()
    try await waitFor { asked(rig) == 2 }
    try await waitFor {
      if case .checking = model.sheet.candidates[0].readiness { false } else { true }
    }
    #expect(model.sheet.pushed && !model.sheet.canPush)
    guard case .choosing = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
  }

  @Test("a computer that did not answer is asked again on its own button")
  func checksAgain() async throws {
    let rig = try scriptedRig(
      """
      {"target": {"withProject": true},
       "faults": [{"on": "target move.target.check", "do": "disconnect", "times": 1}]}
      """)
    let model = model(over: rig)
    model.check()
    try await waitFor {
      if case .failed = model.sheet.candidates[0].readiness { true } else { false }
    }
    model.checkAgain()
    try await waitFor { model.sheet.chosen == 0 }
    #expect(model.sheet.canMove)
  }
}
