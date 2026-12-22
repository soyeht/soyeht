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
