import CoreGraphics
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/pane-header.json` the Mac passes (the desktop client passes
/// them too): the folder a terminal's header names, the model chip's label and the place of the
/// avatar of an avatar pane.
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
    let name = entry["name"].string ?? ""
    func number(_ value: JsonValue, _ key: String) -> CGFloat {
      switch value[key] {
      case .integer(let whole): CGFloat(whole)
      case .number(let fraction): CGFloat(fraction)
      default: .nan
      }
    }
    let given = entry["needs"]
    let needs = AvatarPlaceNeeds(
      conversationWidth: number(given, "conversationWidth"),
      conversationHeight: number(given, "conversationHeight"), under: number(given, "under"),
      underWidth: number(given, "underWidth"), insetX: number(given, "insetX"),
      insetY: number(given, "insetY"), largest: number(given, "largest"),
      smallest: number(given, "smallest"))
    let place = AvatarPlacement.place(
      width: number(entry, "width"), height: number(entry, "height"), needs: needs)
    #expect(place.dock == (entry["dock"].string == "left" ? .left : .top), "\(name)")
    #expect(place.side == number(entry, "side"), "\(name)")
    #expect(place.compact == (entry["compact"] == .bool(true)), "\(name)")
    // Whatever the place, the conversation keeps what it needs, unless the pane is too short.
    let kept: (CGFloat, CGFloat) =
      place.dock == .left
      ? (number(entry, "width") - needs.insetX - place.side, number(entry, "height"))
      : (
        number(entry, "width"),
        number(entry, "height") - needs.insetY - place.side - (place.compact ? 0 : needs.under)
      )
    #expect(
      entry["conversationShort"] == .bool(true)
        || (kept.0 >= needs.conversationWidth && kept.1 >= needs.conversationHeight),
      "\(name)")
  }
}

/// Every section of the vector is passed by the Mac: a new section fails this test until it is.
@Test func everySectionOfTheVectorIsPassed() throws {
  let passed: Set = ["cwd", "modelLabel", "avatarPlace"]
  guard case .object(let sections) = try vector() else {
    Issue.record("the vector is not an object")
    return
  }
  for key in sections.keys where key != "description" {
    #expect(passed.contains(key), "\(key) is not passed")
  }
}
