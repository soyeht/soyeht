import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// The cases of `contracts/vectors/new-pane-terminal.json`.
@Test func theTerminalFormSaysWhatTheSharedVectorSays() throws {
  let vector = try ContractVector.load("new-pane-terminal")
  func harnesses(_ item: JsonValue) throws -> [HarnessInfo] {
    try ContractVector.strings(item["harnesses"], "harnesses").map {
      try vector["catalogue"][$0].decoded(HarnessInfo.self)
    }
  }
  let texts = vector["texts"]
  #expect(
    NewPaneBlocker.terminalHarnessUnavailable.explanation
      == texts["terminalHarnessUnavailable"].string)
  let gone = TerminalHarnessModel.choices([], chosen: "registry.gone-acp").last?.title
  #expect(gone == "Gone" + (texts["unavailableSuffix"].string ?? ""))
  let cases = ContractVector.cases(vector, "cases")
  #expect(cases.count > 6)
  for item in cases {
    let name = item["name"].string ?? ""
    let listed = try harnesses(item)
    let offered = try ContractVector.strings(item["offered"], "offered")
    #expect(TerminalHarnessModel.offered(listed).map(\.id) == offered, "\(name)")
    // The preference is for agents: it never chooses what a terminal runs.
    var form = NewPaneForm(kind: .terminal)
    form.keepOrChooseHarness(in: listed, preferredId: item["preferred"].string)
    #expect(form.terminalHarness == item["default"].string, "\(name)")
  }
  let blockers = ContractVector.cases(vector, "blockers")
  #expect(blockers.count > 7)
  for item in blockers {
    var form = NewPaneForm(kind: .terminal, directory: item["directory"].string ?? "")
    form.terminalHarness = item["chosen"].string ?? ""
    let expected: NewPaneBlocker? =
      switch item["blocker"].string {
      case "noFolder": .noFolder
      case "terminalHarnessUnavailable": .terminalHarnessUnavailable
      default: nil
      }
    let name = item["name"].string ?? ""
    #expect(form.blocker(harnesses: try harnesses(item)) == expected, "\(name)")
  }
}

private func harness(_ id: String, name: String, terminal: Bool = true) -> HarnessInfo {
  HarnessInfo(
    id: id, name: name, available: true, installed: true, capabilities: [], options: [],
    authMethods: [], setupState: .ready, startsInTerminal: terminal)
}

@Test func aNewTerminalFormRunsAPlainShell() {
  let form = NewPaneForm(kind: .terminal, directory: "/repo")
  let harnesses = [harness("a", name: "Alpha"), harness("b", name: "Beta", terminal: false)]
  #expect(form.terminalHarness.isEmpty)
  let choices = TerminalHarnessModel.choices(harnesses, chosen: form.terminalHarness)
  #expect(choices.map(\.title) == ["Plain shell", "Alpha"])
  #expect(choices.map(\.selected) == [true, false])
  #expect(TerminalHarnessModel.title(harnesses, chosen: "") == "Plain shell")
  #expect(form.terminalNote(harnesses: harnesses) == "Open a terminal in the selected folder.")
}

@Test func aChosenHarnessIsNamedByTheControlAndTheNote() {
  var form = NewPaneForm(kind: .terminal, directory: "/repo")
  form.terminalHarness = "a"
  let harnesses = [harness("a", name: "Alpha")]
  #expect(TerminalHarnessModel.title(harnesses, chosen: "a") == "Alpha")
  #expect(TerminalHarnessModel.choices(harnesses, chosen: "a").map(\.selected) == [false, true])
  #expect(
    form.terminalNote(harnesses: harnesses) == "Open Alpha in a terminal in the selected folder.")
  // The terminal's choice and the agent's are apart.
  #expect(form.harness.isEmpty)
}

@Test func aChosenHarnessThatWentAwayStaysListedAndSaysWhyNothingOpens() {
  var form = NewPaneForm(kind: .terminal, directory: "/repo")
  form.terminalHarness = "registry.gone-acp"
  let choices = TerminalHarnessModel.choices([], chosen: form.terminalHarness)
  #expect(choices.map(\.title) == ["Plain shell", "Gone (unavailable)"])
  #expect(choices.map(\.selected) == [false, true])
  #expect(!form.canCreate(harnesses: []))
  #expect(
    form.terminalNote(harnesses: []) == NewPaneBlocker.terminalHarnessUnavailable.explanation)
}

@MainActor @Test func aTerminalFormAsksForTheChosenHarnessAndLetsTheEngineNameThePane()
  async throws
{
  for (chosen, name) in [("", "Terminal"), ("registry.alpha", nil)] as [(String, String?)] {
    let client = EngineClient(socket: "/tmp/new-pane-harness.sock")
    var seen: [JsonValue] = []
    client.requestStub = { method, params in
      guard method == .paneCreate else { throw ClientFailure.invalidFrame }
      seen.append(params)
      return .object(["paneId": .string("p1")])
    }
    var form = NewPaneForm(kind: .terminal, directory: "/repo", workspaceId: "w1")
    form.terminalHarness = chosen

    _ = try await client.createPane(form)

    let params = try #require(seen.first)
    #expect(params["mode"].string == "terminal")
    #expect(params["harness"].string == (chosen.isEmpty ? nil : chosen))
    #expect(params["name"].string == name)
  }
}

@Test func theHeaderOfATerminalNamesTheHarnessItRuns() throws {
  func pane(mode: String, harness: String?) throws -> Pane {
    var fields =
      #"{"paneId":"p","workspaceId":"w","name":"Shell","cwd":"/","mode":"\#(mode)","#
      + #""state":"idle","source":"none","confidence":0,"phrase":"","generation":1,"cols":80,"#
      + #""rows":24,"record":false"#
    if let harness { fields += #","terminalHarness":\#(harness)"# }
    return try JSONDecoder().decode(Pane.self, from: Data((fields + "}").utf8))
  }
  let running = #"{"id":"registry.alpha","name":"Alpha Code","version":"2.1"}"#
  let badge = try #require(
    TerminalHarnessBadge(pane: pane(mode: "terminal", harness: running)))
  #expect(badge.title == "Alpha Code")
  #expect(badge.help == "Alpha Code 2.1 runs in this terminal")
  let unversioned = #"{"id":"registry.alpha","name":"Alpha Code"}"#
  #expect(
    try TerminalHarnessBadge(pane: pane(mode: "terminal", harness: unversioned))?.help
      == "Alpha Code runs in this terminal")
  #expect(try TerminalHarnessBadge(pane: pane(mode: "terminal", harness: nil)) == nil)
  #expect(try TerminalHarnessBadge(pane: pane(mode: "agent", harness: running)) == nil)
}

@Test func aStartedAgainTerminalIsANewShellOnlyWhenItRanOne() throws {
  func pane(generation: Int, harness: String) throws -> Pane {
    let fields =
      #"{"paneId":"p","workspaceId":"w","name":"Shell","cwd":"/","mode":"terminal","#
      + #""state":"idle","source":"none","confidence":0,"phrase":"","cols":80,"rows":24,"#
      + #""record":false,"generation":\#(generation)\#(harness)}"#
    return try JSONDecoder().decode(Pane.self, from: Data(fields.utf8))
  }
  let running = #","terminalHarness":{"id":"registry.alpha","name":"Alpha"}"#
  #expect(try TerminalHarnessModel.restartNote(pane: pane(generation: 1, harness: "")) == nil)
  #expect(
    try TerminalHarnessModel.restartNote(pane: pane(generation: 2, harness: "")) == "· new shell")
  #expect(
    try TerminalHarnessModel.restartNote(pane: pane(generation: 2, harness: running))
      == "· started again")
}
