import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The model of the sheet over the scripted engines of the move vector: what the person's choices
/// make the carriers ask, and what the carriers' answers leave on the sheet.

/// A model over the computer of a rig, and the ones `before` it in the list.
@MainActor
private func model(
  over rig: MoveRig, open: (index: Int, moveId: String)? = nil, committed: Bool = false,
  before: [MoveComputer] = [],
  ends: @escaping @MainActor (String) -> MoveEnds = { _ in MoveEnds() }
) -> MoveSheetModel {
  MoveSheetModel(
    paneId: "pane-1", here: "laptop", harness: "Claude Code",
    source: MoveParty(
      machine: rig.source, peer: MovePeer(engineId: "engine-laptop", name: "laptop")),
    computers: before + [
      MoveComputer(
        engineId: "engine-server", name: "server",
        party: MoveParty(
          machine: rig.target, peer: MovePeer(engineId: "engine-server", name: "server")),
        offersMove: true)
    ],
    open: open, committed: committed, ends: ends, time: MoveClock(world: rig.world))
}

/// A model whose move committed on the source and waits at the target that does not answer: the
/// pause of "The session left laptop".
@MainActor
private func committedAndPaused(
  ends: @escaping @MainActor (String) -> MoveEnds = { _ in MoveEnds() }
) async throws -> (rig: MoveRig, model: MoveSheetModel) {
  let rig = try scriptedRig(
    """
    {"target": {"withProject": true}, "source": {"statusCommitSeq": "9"},
     "faults": [{"on": "target move.status", "do": "disconnect", "times": 99}]}
    """)
  let model = model(over: rig, ends: ends)
  model.check()
  try await waitUntil { model.sheet.chosen == 0 }
  model.move()
  try await waitUntil {
    if case .ended(.paused) = model.sheet.stage { true } else { false }
  }
  return (rig, model)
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
    try await waitUntil { model.sheet.chosen == 0 }
    #expect(model.sheet.canMove)
    model.move()
    try await waitUntil {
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
    try await waitUntil { model.sheet.canPush }
    #expect(asked(rig) == 1)
    model.push()
    try await waitUntil { asked(rig) == 2 }
    try await waitUntil {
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
    try await waitUntil { model.sheet.chosen == 0 }
    #expect(asked(rig) == 1)
  }

  @Test("a computer that never answers holds the choice until its request times out")
  func aSilentComputerIsWaitedForAsLongAsItsRequest() async throws {
    let rig = try scriptedRig("{\"target\": {\"withProject\": true}}")
    let (client, gate) = (EngineClient(socket: ""), MoveGate())
    client.requestStub = { method, _ in
      await gate.hold()
      throw ClientFailure.requestTimeout(method.rawValue)
    }
    let silent = MoveComputer(
      engineId: "engine-silent", name: "silent",
      party: MoveParty(
        machine: EngineMoveMachine(client: client),
        peer: MovePeer(engineId: "engine-silent", name: "silent")), offersMove: nil)
    let model = model(over: rig, before: [silent])
    model.check()
    await gate.untilHeld()
    try await waitUntil {
      if case .ready = model.sheet.candidates[1].readiness { true } else { false }
    }
    #expect(model.sheet.chosen == nil && !model.sheet.canMove, "the first may still answer")
    await gate.release()
    try await waitUntil { model.sheet.chosen == 1 }
    #expect(model.sheet.canMove)
    guard case .failed = model.sheet.candidates[0].readiness else {
      Issue.record("\(model.sheet.candidates[0].readiness)")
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
    try await waitUntil {
      if case .failed = model.sheet.candidates[0].readiness { true } else { false }
    }
    model.checkAgain()
    try await waitUntil { model.sheet.chosen == 0 }
    #expect(model.sheet.canMove)
  }

  @Test("Finish and then Cancel on a committed move whose target is offline leave it paused")
  func cancelledFinishStaysPaused() async throws {
    let (rig, model) = try await committedAndPaused()
    let moveId = model.sheet.moveId
    #expect(moveId != nil && model.sheet.canDismiss)

    model.decide(.finish)
    // Finish reads the target, which does not answer; the person gives up waiting.
    try await waitUntil { sent(rig, "target move.status").count >= 2 }
    model.cancel()
    try await waitUntil {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.paused(let kept, let pause)) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(kept == moveId, "the move the answers name is the one that was held")
    #expect(pause == .nowhere && model.paused?.actions == [.finish, .cancelMove, .force])
    #expect(model.paused?.lines.first?.hasPrefix("The session left laptop") == true)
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
    try await waitUntil {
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
    try await waitUntil {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.paused(let moveId, .nowhere)) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(moveId == "move-1" && model.sheet.canDismiss)
  }

  @Test("Bring it back from a committed record seeds committed so a source pause offers Force")
  func bringItBackSeedsCommitted() async throws {
    let rig = try scriptedRig(
      """
      {"start": {"source": "committed", "target": "arrived"},
       "faults": [{"on": "source move.status", "do": "fail", "times": 1}]}
      """)
    let model = model(over: rig, open: (0, "move-1"), committed: true)
    model.decide(.cancelMove)
    try await waitUntil {
      if case .ended = model.sheet.stage { true } else { false }
    }
    guard case .ended(.paused(_, .cancellingHere(committed: true))) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    #expect(model.paused?.actions == [.force])
  }

  @Test("a target reconnect clears a pending release confirmation so the next drop asks again")
  func reconnectClearsReleaseConfirmation() async throws {
    var reaches = false
    let (_, model) = try await committedAndPaused { _ in MoveEnds(reaches: reaches) }
    model.decide(.force)
    #expect(model.releaseQuestion != nil)

    reaches = true
    #expect(model.releaseQuestion == nil)
    model.forgetRelease()

    reaches = false
    #expect(model.releaseQuestion == nil, "must not reappear unprompted")
    model.decide(.force)
    #expect(model.releaseQuestion != nil, "must ask again instead of force-releasing")
    guard case .ended(.paused) = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    model.decide(.force)
    #expect(model.releaseQuestion == nil)
    guard case .moving = model.sheet.stage else {
      Issue.record("\(model.sheet.stage)")
      return
    }
    model.cancel()
  }
}
