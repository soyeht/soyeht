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

@Test func theAvatarIsPlacedAsTheVectorSays() throws {
  let cases = try #require(try vector()["avatarPlace"].array)
  #expect(!cases.isEmpty)
  for entry in cases {
    try ContractVector.expectKeys(
      entry,
      ["name", "width", "height", "needs", "dock", "side", "compact", "conversationShort"],
      "an avatarPlace case")
    let name = entry["name"].string ?? ""
    let needs = entry["needs"]
    try ContractVector.expectKeys(
      needs,
      [
        "conversationWidth", "conversationHeight", "under", "insetX", "insetY", "largest",
        "smallest",
      ], "the needs of \(name)")
    func number(_ value: JsonValue, _ key: String) throws -> Double {
      try #require(value[key].double, "\(name): \(key)")
    }
    let place = AvatarPlace.place(
      width: try number(entry, "width"), height: try number(entry, "height"),
      needs: AvatarPlaceNeeds(
        conversationWidth: try number(needs, "conversationWidth"),
        conversationHeight: try number(needs, "conversationHeight"),
        under: try number(needs, "under"), insetX: try number(needs, "insetX"),
        insetY: try number(needs, "insetY"), largest: try number(needs, "largest"),
        smallest: try number(needs, "smallest")))
    #expect(place.dock == (entry["dock"].string == "left" ? .left : .top), "\(name)")
    #expect(place.side == (try number(entry, "side")), "\(name)")
    #expect(place.compact == entry["compact"].bool, "\(name)")
    // Whatever the place, the conversation keeps what it needs, unless the pane is too short.
    let width = try number(entry, "width")
    let height = try number(entry, "height")
    let insetX = try number(needs, "insetX")
    let insetY = try number(needs, "insetY")
    let under = try place.compact ? 0 : number(needs, "under")
    let keptWidth = place.dock == .left ? width - insetX - place.side : width
    let keptHeight = place.dock == .left ? height : height - insetY - place.side - under
    let neededWidth = try number(needs, "conversationWidth")
    let neededHeight = try number(needs, "conversationHeight")
    let enough = keptWidth >= neededWidth && keptHeight >= neededHeight
    #expect(entry["conversationShort"].bool == true || enough, "\(name)")
  }
}
