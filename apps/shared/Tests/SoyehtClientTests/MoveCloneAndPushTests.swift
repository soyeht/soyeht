import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// "Clone it there" (section 5.6) and "Push the branch" (section 8.4) as the carrier and the sheet's
/// model carry them: the cases of `src/move/tests/` of the Windows and Linux app that the vector
/// cannot say.

private func rig(_ config: String) throws -> MoveRig {
  MoveRig(
    scenario: try ContractVector.load("move")["carrier"]["scenario"], testCase: json(config))
}

private func sent(_ rig: MoveRig, _ label: String) -> [JsonValue] {
  rig.world.sent.withLock { $0 }.filter { $0.label == label }.map(\.params)
}

private func carrier(_ rig: MoveRig) -> MoveCarrier {
  MoveCarrier(
    source: MoveParty(
      machine: rig.source, peer: MovePeer(engineId: "engine-laptop", name: "laptop")),
    target: MoveParty(
      machine: rig.target, peer: MovePeer(engineId: "engine-server", name: "server")),
    time: MoveClock(world: rig.world), report: { _ in })
}

@Suite("Clone it there and Push the branch")
struct MoveCloneAndPushTests {
  @Test("a target with no project that can clone it is not a refusal")
  func cloneableTarget() async throws {
    let rig = try rig(
      "{\"target\": {\"refuse\": \"repository_not_found\", \"cloneable\": true}}")
    guard case .checked(let found) = await carrier(rig).check(paneId: "pane-1") else {
      Issue.record("the check stopped")
      return
    }
    #expect(found.target.cloneable == true && !found.target.ready)
  }

  @Test("a target that cannot clone is refused as before")
  func notCloneable() async throws {
    let rig = try rig("{\"target\": {\"refuse\": \"repository_not_found\"}}")
    guard case .stopped(.refused(let refused)) = await carrier(rig).check(paneId: "pane-1") else {
      Issue.record("the check did not refuse")
      return
    }
    #expect(refused.side == .target)
    #expect(refused.findings.map(\.reason) == [.repository_not_found])
  }

  @Test("a target that is refused for another reason too is not cloned into")
  func cloneableButRefused() async throws {
    let rig = try rig("{\"target\": {\"refuse\": \"no_space\", \"cloneable\": true}}")
    guard case .stopped(.refused) = await carrier(rig).check(paneId: "pane-1") else {
      Issue.record("the check did not refuse")
      return
    }
  }

  @Test("a clone is received with the clone flag and with no workspace")
  func receivesTheClone() async throws {
    let rig = try rig("{}")
    var choice = MoveChoice()
    choice.paneId = "pane-1"
    choice.cloneProject = true
    choice.trustWorktree = true
    _ = await carrier(rig).run(MoveControl(), choice)
    let received = try #require(sent(rig, "target move.receive").first)
    #expect(received["clone"].bool == true)
    #expect(received["workspaceId"].string == nil)
  }

  @Test("a push asks the source once with a key of its own and answers the branch")
  func pushes() async throws {
    let rig = try rig("{}")
    guard case .success(let pushed) = await carrier(rig).push(paneId: "pane-1") else {
      Issue.record("the push failed")
      return
    }
    #expect(pushed.branch == "feat/x")
    let asked = sent(rig, "source move.push")
    #expect(asked.count == 1)
    #expect(asked[0]["paneId"].string == "pane-1")
    #expect(asked[0]["idempotencyKey"].string?.isEmpty == false)
  }

  @Test("a push the engine refuses ends on the reason it gave")
  func pushRefused() async throws {
    let rig = try rig("{\"source\": {\"pushRefuse\": \"push_failed\"}}")
    guard case .failure(let failure) = await carrier(rig).push(paneId: "pane-1") else {
      Issue.record("the push worked")
      return
    }
    guard case .refused(let refused) = failure.outcome else {
      Issue.record("\(failure.outcome)")
      return
    }
    #expect(refused.findings.map(\.reason) == [.push_failed])
  }

  @Test("a push waits for the engine's deadline and the margin, like a harness switch")
  func pushDeadline() {
    #expect(
      EngineMoveMachine.timeout(of: .movePush)
        == Double(ProtocolLimits.movePushTimeoutSec) + ClientPolicy.engineDeadlineMarginSeconds)
    #expect(EngineMoveMachine.timeout(of: .moveCheck) == defaultRequestTimeout)
    #expect(EngineMoveMachine.timeout(of: .movePush) > defaultRequestTimeout)
  }

  @Test("what the client failed with is what the carrier is told")
  func failures() {
    for lost in [ClientFailure.disconnected, .timeout] {
      guard case .lost = EngineMoveMachine.failure(of: lost) else {
        Issue.record("\(lost) is not a lost connection")
        continue
      }
    }
    let refused = RpcError(
      code: -32000, message: "refused",
      data: ErrorData(kind: .move_refused, moveReason: .push_failed, side: .source))
    guard case .remote(let kept) = EngineMoveMachine.failure(of: .moveRemote(refused)) else {
      Issue.record("not remote")
      return
    }
    #expect(kept.data.moveReason == .push_failed && kept.data.side == .source)
  }

  @Test("the sheet's model checks every computer, then moves to the chosen one")
  @MainActor func modelMoves() async throws {
    let rig = try rig("{\"target\": {\"withProject\": true}}")
    let model = MoveSheetModel(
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
}

/// Waits for a state the model reaches on its own, for at most a few seconds.
@MainActor
private func waitFor(_ reached: @MainActor () -> Bool) async throws {
  for _ in 0..<400 where !reached() { try await Task.sleep(for: .milliseconds(10)) }
  #expect(reached())
}
