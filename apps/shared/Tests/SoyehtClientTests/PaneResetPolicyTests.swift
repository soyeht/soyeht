import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/pane-reset.json`, which the client for Linux and Windows
/// passes as well.
@Test func theConversationStartsOverAsTheVectorSays() throws {
  let vector = try ContractVector.load("pane-reset")
  #expect(PaneResetPolicy.action == vector["action"].string)
  #expect(PaneHeaderAction.newConversation.title == vector["action"].string)
  #expect(PaneResetPolicy.confirmation.title == vector["confirm"]["title"].string)
  #expect(PaneResetPolicy.confirmation.message == vector["confirm"]["message"].string)
  #expect(PaneResetPolicy.confirmation.confirmTitle == vector["confirm"]["confirmTitle"].string)
  for item in ContractVector.cases(vector, "offered") {
    let name = item["name"].string ?? ""
    let mode = try #require(PaneMode(rawValue: item["mode"].string ?? ""), "\(name)")
    let avatar = try need(item["avatar"].bool, "\(name): avatar")
    let expected = try need(item["offered"].bool, "\(name): offered")
    #expect(PaneResetPolicy.isOffered(mode: mode, isAvatar: avatar) == expected, "\(name)")
    let controls = PaneHeaderControls(mode: mode, isAvatar: avatar)
    #expect(controls.actions.contains(.newConversation) == expected, "\(name)")
    #expect(controls.overflow.contains(.newConversation) == expected, "\(name)")
  }
}

/// The `available` cases: the base pane of the vector with the fields each case gives.
@Test func theMenuItemIsChosenOnlyWhenTheEngineWouldTakeTheReset() throws {
  let vector = try ContractVector.load("pane-reset")
  for item in ContractVector.cases(vector, "available") {
    let name = item["name"].string ?? ""
    guard case .object(var pane) = vector["pane"], case .object(var agent) = vector["pane"]["agent"]
    else {
      Issue.record("the base pane")
      return
    }
    if case .object(let fields) = item["agent"] { agent.merge(fields) { _, given in given } }
    if case .object(let fields) = item["pane"] { pane.merge(fields) { _, given in given } }
    pane["agent"] = .object(agent)
    let expected = try need(item["available"].bool, "\(name): available")
    let decoded = try JsonValue.object(pane).decoded(Pane.self)
    #expect(PaneResetPolicy.isAvailable(decoded) == expected, "\(name)")
  }
}

@MainActor @Test func aConversationStartedOverIsGoneFromTheReplicaAtOnce() throws {
  let client = EngineClient(socket: "/tmp/sn-pane-reset/engine.sock")
  let said = try JSONDecoder().decode(
    TranscriptMessage.self,
    from: Data(
      """
      {"localId": "m1", "generation": 1, "seq": "1", "role": "user", "kind": "message",
       "text": "old question", "complete": true}
      """.utf8))
  client.agentPanes.update("p") { $0.merge([said]) }
  #expect(client.agentPanes["p"]?.messages.count == 1)
  let before = client.agentReadEpoch(of: "p")

  let reset = try JSONDecoder().decode(
    JsonValue.self,
    from: Data(
      """
      {"eventId": "9", "at": "2026-12-22T10:00:00Z", "paneId": "p", "generation": 2}
      """.utf8))
  try client.applyAgentEvent(.paneSessionReset, reset)

  #expect(client.agentPanes["p"]?.messages.isEmpty == true)
  #expect(client.agentReadEpoch(of: "p").replays != before.replays)
}
