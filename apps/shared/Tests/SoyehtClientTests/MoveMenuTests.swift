import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The item "Move to…": the `menu` section of `contracts/vectors/move.json`, which the Windows and Linux
/// app passes too.
@Suite("Which moves are offered")
struct MoveMenuTests {
  private func offer(_ value: JsonValue) throws -> MoveOffer {
    try ContractVector.expectKeys(value, ["name", "offers"], "a computer")
    return MoveOffer(name: try need(value["name"].string, "name"), offersMove: value["offers"].bool)
  }

  @Test("the item of the Pane menu works, or says why not, as the vector says")
  func everyRow() throws {
    for found in ContractVector.cases(try ContractVector.load("move")["menu"], "cases") {
      let name = try need(found["name"].string, "name")
      try ContractVector.expectKeys(
        found, ["name", "pane", "connected", "source", "others", "offered", "reason"], name)
      let pane = found["pane"]
      try ContractVector.expectKeys(pane, ["mode", "movedTo", "moving"], "\(name): the pane")
      let offers = (
        source: try offer(found["source"]), others: try need(found["others"].array, name).map(offer)
      )
      let entry = MoveMenuEntry.of(
        mode: try need(PaneMode(rawValue: pane["mode"].string ?? ""), name),
        movedTo: pane["movedTo"].string, moving: try need(pane["moving"].bool, name),
        connected: try need(found["connected"].bool, name), offers: { offers })
      let offered = try need(found["offered"].bool, name)
      #expect(entry == (offered ? .enabled : .disabled(found["reason"].string)), "\(name)")
    }
  }

  /// The sentence of a terminal is about a program that runs there. The Pane menu acts on every kind
  /// of pane, and the menu of the Windows and Linux app shows the row on these two alone.
  @Test("a pane that holds no conversation is dimmed with nothing to say")
  func otherPanes() {
    for mode in PaneMode.allCases where mode != .agent && mode != .terminal {
      let entry = MoveMenuEntry.of(
        mode: mode, movedTo: nil, moving: false, connected: true, offers: { nil })
      #expect(entry == .disabled(nil), "\(mode)")
    }
  }
}
