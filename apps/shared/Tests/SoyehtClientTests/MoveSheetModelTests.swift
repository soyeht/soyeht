import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The model of the sheet over the scripted engines of the move vector: what the person's choices
/// make the carriers ask, and what the carriers' answers leave on the sheet.

/// A model over the one computer of a rig.
@MainActor
private func model(over rig: MoveRig, open: (index: Int, moveId: String)? = nil)
  -> MoveSheetModel
{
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
    open: open, time: MoveClock(world: rig.world))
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

  @Test("Try again does not ask a computer whose answer is still on its way")
  func checkAgainLeavesASlowComputerAlone() async throws {
    let rig = try scriptedRig("{\"target\": {\"withProject\": true}}")
    let model = model(over: rig)
    model.check()
    // Nothing has answered yet: the one computer is asked and waited for, not asked a second time.
    model.checkAgain()
    try await waitFor { model.sheet.chosen == 0 }
    #expect(asked(rig) == 1)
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

  @Test("Finish and then Cancel on a committed move whose target is offline leave it paused")
  func cancelledFinishStaysPaused() async throws {
    let rig = try scriptedRig(
      """
      {"target": {"withProject": true}, "source": {"statusCommitSeq": "9"},
       "faults": [{"on": "target move.status", "do": "disconnect", "times": 99}]}
      """)
    let model = model(over: rig)
    model.check()
    try await waitFor { model.sheet.chosen == 0 }
    model.move()
    try await waitFor {
      if case .ended(.paused) = model.sheet.stage { true } else { false }
    }
    let moveId = model.sheet.moveId
    #expect(moveId != nil && !model.sheet.canDismiss)

    model.decide(.finish)
    // Finish reads the target, which does not answer; the person gives up waiting.
    try await waitFor { sent(rig, "target move.status").count >= 2 }
    model.cancel()
    try await waitFor {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.paused(let kept, _, let actions)) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(kept == moveId, "the move the answers name is the one that was held")
    #expect(actions.contains(.cancelMove) && actions.contains(.force) && !model.sheet.canDismiss)
  }

  @Test("a sheet over an open move asks the computers nothing and does what the banner asked")
  func reopensAMove() async throws {
    let rig = try scriptedRig("{\"start\": {\"source\": \"prepared\", \"target\": \"arrived\"}}")
    let model = model(over: rig, open: (0, "move-1"))
    guard case .moving = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    model.check()
    #expect(asked(rig) == 0)
    model.decide(.cancelMove)
    try await waitFor {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.stopped(let lines, _)) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(lines.first == ClientPolicy.moveCancelled)
  }

  @Test("Finish on a committed move whose target is gone leaves it paused for the person")
  func reopenedAndPaused() async throws {
    let rig = try scriptedRig(
      "{\"start\": {\"source\": \"committed\", \"target\": \"cancelled\"}}")
    let model = model(over: rig, open: (0, "move-1"))
    model.decide(.finish)
    try await waitFor {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.paused(let moveId, _, let actions)) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(moveId == "move-1" && actions.contains(.force) && !model.sheet.canDismiss)
  }
}
