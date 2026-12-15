import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func modes(_ item: JsonValue) throws -> AgentPermissionModes {
  let choices = try need(item["options"].array, "options").map { choice in
    ConfigChoice(
      value: choice["value"].string ?? "", name: choice["name"].string ?? "",
      kind: choice["kind"].string)
  }
  let option = ConfigOption(
    id: "mode", name: "Mode", category: "mode", type: .select,
    currentValue: item["current"].string.map { .v0($0) } ?? .v1(false), options: choices)
  let operation = item["pending"].string.map {
    ConfigOperation(operationId: "o", configId: "mode", value: .v0($0), startedAt: "now")
  }
  return try #require(AgentPermissionModes(options: [option], operation: operation))
}

@Test(arguments: try ContractVector.cases(ContractVector.load("safe-defaults"), "permissionChip"))
func permissionChipFollowsTheVector(_ item: JsonValue) throws {
  let shown = try SafeDefaultsPresentation.permissionChip(modes(item))
  let expected = item["shown"].bool ?? true
  #expect((shown != nil) == expected, "the chip is absent when the selector names no mode")
  guard let chip = shown else { return }
  #expect(chip.title == item["title"].string)
  #expect(chip.fullAccess == item["fullAccess"].bool)
  #expect(chip.applying == item["applying"].bool)
  #expect(
    chip.help.hasPrefix(ClientPolicy.permissionFullAccessNote) == chip.fullAccess,
    "only a full access chip leads with the warning")
  #expect(chip.help.hasSuffix(ClientPolicy.permissionChipHelp))
}

@Test(arguments: try ContractVector.cases(ContractVector.load("safe-defaults"), "trustChip"))
func trustChipFollowsTheVector(_ item: JsonValue) throws {
  let trust = item["trust"].string.flatMap(ProjectTrust.init(rawValue:))
  let chip = SafeDefaultsPresentation.trustChip(trust)
  #expect((chip != nil) == item["shown"].bool)
  guard let chip else { return }
  #expect(chip.restricted == item["restricted"].bool)
  #expect(chip.label == item["label"].string)
  #expect(chip.help.hasSuffix(ClientPolicy.projectTrustChipHelp))
}

@Test func privacyPageIntroducesTheNetworkCallsWithOneHeading() {
  let lines = SafeDefaultsPresentation.privacy
  #expect(lines.filter(\.isHeading).map(\.text) == [ClientPolicy.privacyNetworkHeading])
  #expect(lines.allSatisfy { !$0.text.isEmpty })
  #expect(lines.first?.text == ClientPolicy.privacyNoTelemetry)
  #expect(lines.last?.text == ClientPolicy.privacyPolicyPointer)
}

@Test func theHeaderKeepsRoomForTheModeChipBeforeFoldingTheActions() {
  let metrics = PaneHeaderLayoutMetrics(
    horizontalPadding: 24, spacing: 7, stateDotWidth: 7, readableTitleWidth: 56,
    summaryWidth: 72, statusWidth: 84, actionWidth: 24, modeWidth: 100)
  let policy = PaneHeaderLayoutPolicy(metrics: metrics)
  let inline = policy.requiredWidth(
    actionCount: 3, includesSummary: true, includesStatus: true, includesMode: true)
  let without = policy.requiredWidth(
    actionCount: 3, includesSummary: true, includesStatus: true)
  #expect(inline == without + 100 + 7)
  #expect(
    policy.plan(
      availableWidth: inline - 1, actionCount: 3, hasSummary: true, hasStatus: true,
      hasMode: true
    ).actionPlacement == .menu)
  #expect(
    policy.plan(
      availableWidth: inline, actionCount: 3, hasSummary: true, hasStatus: true, hasMode: true
    ).actionPlacement == .inline)
}
