import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/pane-zoom.json`, which the desktop client passes as well.
@Test func theZoomFollowsTheRulesTheDesktopFollows() throws {
  let sequences = try #require(try ContractVector.load("pane-zoom")["sequences"].array)
  for sequence in sequences {
    var zoom = PaneZoom()
    var focused = sequence["focused"].string
    for step in try #require(sequence["steps"].array) {
      switch step["do"].string {
      case "toggle": zoom.toggle(focused: focused)
      case "escape": zoom.escape(keyboardOwnsIt: step["owned"] == .bool(true))
      case "focus":
        focused = step["pane"].string
        zoom.focusChanged(to: focused)
      default: zoom.leave()
      }
      #expect(
        zoom.shown(focused: focused) == step["shown"].string,
        "\(sequence["name"].string ?? ""): \(step["do"].string ?? "")")
    }
  }
}
