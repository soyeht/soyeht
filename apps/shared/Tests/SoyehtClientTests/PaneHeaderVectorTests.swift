import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/pane-header.json` the Mac passes (the desktop client passes
/// them too): the folder a terminal's header names and the model chip's label.
private func vector() throws -> JsonValue { try ContractVector.load("pane-header") }

@Test func aTerminalHeaderNamesItsFolderAsTheVectorSays() throws {
  let cases = try #require(try vector()["cwd"].array)
  #expect(!cases.isEmpty)
  for entry in cases {
    try ContractVector.expectKeys(entry, ["name", "path", "home", "label"], "a cwd case")
    let name = entry["name"].string ?? ""
    let label = PaneFolderText.display(
      cwd: try #require(entry["path"].string), home: entry["home"].string)
    #expect(label == entry["label"].string, "\(name)")
  }
}

@Test func theModelChipNamesTheModelAsTheVectorSays() throws {
  let cases = try #require(try vector()["modelLabel"].array)
  #expect(!cases.isEmpty)
  for entry in cases {
    try ContractVector.expectKeys(entry, ["name", "model", "label"], "a modelLabel case")
    let name = entry["name"].string ?? ""
    let model = try #require(entry["model"].string)
    let option = ConfigOption(
      id: "model", name: "Model", category: "model", type: .select, currentValue: .v0("m"),
      options: [ConfigChoice(value: "m", name: model)])
    let menu = try #require(AgentConfigMenu(option: option, operation: nil))
    #expect(menu.chipLabel == entry["label"].string, "\(name)")
    // The menu and a screen reader keep the whole name.
    #expect(menu.label == model, "\(name)")
  }
}
