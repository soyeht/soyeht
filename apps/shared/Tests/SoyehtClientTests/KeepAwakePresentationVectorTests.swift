import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let texts = [
  "keepAwakePausedFloor": ClientPolicy.keepAwakePausedFloor,
  "keepAwakePausedBatteryOnly": ClientPolicy.keepAwakePausedBatteryOnly,
  "keepAwakeAgentIdle": ClientPolicy.keepAwakeAgentIdle,
  "keepAwakeUnsupported": ClientPolicy.keepAwakeUnsupported,
  "keepAwakeFailed": ClientPolicy.keepAwakeFailed,
]

private func name(_ mode: KeepAwakePresentation.Mode) -> String {
  switch mode {
  case .off: "off"
  case .on: "on"
  case .paused: "paused"
  case .unsupported: "unsupported"
  case .failed: "failed"
  case .needsApproval: "needs_approval"
  case .unavailable: "unavailable"
  }
}

private func name(_ tone: KeepAwakePresentation.Tone) -> String {
  switch tone {
  case .quiet: "quiet"
  case .active: "active"
  case .warning: "warning"
  }
}

private func line(_ value: JsonValue, _ what: String) throws -> String? {
  if value == .null { return nil }
  try ContractVector.expectKeys(value, ["key", "percent"], what)
  let key = try need(value["key"].string, "\(what) key")
  let text = try need(texts[key], "\(what) text \(key)")
  guard let percent = value["percent"].string else { return text }
  return text.replacingOccurrences(of: "{percent}", with: percent)
}

@Test func theSharedKeepAwakeCasesHold() throws {
  let vector = try ContractVector.load("keep-awake-presentation")
  for entry in ContractVector.cases(vector, "cases") {
    try ContractVector.expectKeys(entry, ["name", "in", "out"], "a case")
    let what = try need(entry["name"].string, "name")
    let input = entry["in"]
    try ContractVector.expectKeys(
      input, ["status", "floor", "pending", "helperNeedsApproval", "connected"], what)
    let status = try JSONDecoder().decode(
      PowerStatus?.self, from: JSONEncoder().encode(input["status"]))
    let shown = KeepAwakePresentation(
      status: status,
      floorPercent: input["floor"].double.map { Int($0) }
        ?? PowerReplica.defaultBatteryFloorPercent,
      pendingKeepAwake: input["pending"].bool,
      helperNeedsApproval: input["helperNeedsApproval"].bool ?? false,
      connected: input["connected"].bool ?? true,
      locale: Locale(identifier: "en_GB"), timeZone: .gmt)

    let output = entry["out"]
    try ContractVector.expectKeys(
      output,
      [
        "mode", "tone", "buttonOn", "switchOn", "canChange", "canChooseFloor", "line",
        "staysUntil", "lidNote", "batteryNote", "approval",
      ], what)
    #expect(name(shown.mode) == output["mode"].string, "\(what)")
    #expect(name(shown.tone) == output["tone"].string, "\(what)")
    #expect(shown.isOn == output["buttonOn"].bool, "\(what)")
    #expect(shown.isAsked == output["switchOn"].bool, "\(what)")
    #expect(shown.canChange == output["canChange"].bool, "\(what)")
    #expect(shown.canChooseFloor == output["canChooseFloor"].bool, "\(what)")
    #expect(shown.statusLine == (try line(output["line"], what)), "\(what)")
    // The vector's instants are in UTC, which the 24-hour clock here writes as they are.
    let until = output["staysUntil"].string.map {
      ClientPolicy.keepAwakeStaysUntil.replacingOccurrences(
        of: "{time}", with: String($0.dropFirst(11).prefix(5)))
    }
    #expect(shown.releaseLine == until, "\(what)")
    #expect((shown.lidNote != nil) == (output["lidNote"].bool ?? false), "\(what)")
    #expect((shown.batteryNote != nil) == (output["batteryNote"].bool ?? false), "\(what)")
    #expect((shown.approval != nil) == (output["approval"].bool ?? false), "\(what)")
  }
}
