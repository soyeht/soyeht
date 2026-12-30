import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

#if os(macOS)
  import AppKit
#endif

private func harness(_ id: String, name: String? = nil, available: Bool = true) -> HarnessInfo {
  HarnessInfo(
    id: id, name: name ?? id, available: available, capabilities: [], options: [],
    authMethods: [], setupState: available ? .ready : .not_installed)
}

@Test func aTerminalNeedsOnlyAFolder() {
  var form = NewPaneForm(kind: .terminal)
  #expect(form.blocker(harnesses: []) == .noFolder)
  form.directory = "/Users/me/project"
  #expect(form.blocker(harnesses: []) == nil)
  #expect(form.canCreate(harnesses: []))
}

@Test func anAgentNeedsAReadyHarnessAndAShortFirstMessage() {
  let harnesses = [harness("ready"), harness("missing", available: false)]
  var form = NewPaneForm(kind: .agent, directory: "/repo")
  #expect(form.blocker(harnesses: harnesses) == .noAgent)
  form.harness = "missing"
  #expect(form.blocker(harnesses: harnesses) == .agentUnavailable)
  form.harness = "ready"
  #expect(form.blocker(harnesses: harnesses) == nil)
  form.prompt = String(repeating: "a", count: ProtocolLimits.promptBytes + 1)
  #expect(form.blocker(harnesses: harnesses) == .promptTooLong)
  form.prompt = "  hello \n"
  #expect(form.firstPrompt == "hello")
  #expect(form.blocker(harnesses: harnesses) == nil)
}

@Test func aWritingPaneNeedsATitleAndNeverCreatesTwice() {
  var form = NewPaneForm(kind: .writing(.texts), directory: "/repo")
  #expect(form.blocker(harnesses: []) == .noTitle)
  form.title = "   "
  #expect(form.blocker(harnesses: []) == .noTitle)
  form.title = "Chapter one"
  #expect(form.canCreate(harnesses: []))
  #expect(!form.canCreate(harnesses: [], submitting: true))
}

@Test func theFormSaysWhyItCannotCreateThePane() {
  func refusal(_ directory: String, answers: Bool = true, folders: Bool = true) -> String? {
    NewPaneForm(kind: .terminal, directory: directory)
      .refusal(harnesses: [], engineAnswers: answers, choosesFolders: folders)
  }
  #expect(refusal("/w") == nil)
  #expect(refusal("") == NewPaneBlocker.noFolder.explanation)
  #expect(refusal("", folders: false) == ClientPolicy.machineFolderNotChoosable)
  #expect(refusal("/w", answers: false) == PaneMenuAvailability.waitsForEngine)
}

@Test func choosingAnotherHarnessDropsTheModelEffortAndModeOfTheOldOne() {
  var form = NewPaneForm()
  form.chooseHarness("a")
  form.model = "big"
  form.effort = "high"
  form.permissionMode = "plan"
  form.chooseHarness("a")
  #expect(form.model == "big")
  form.chooseHarness("b")
  #expect(form.model.isEmpty && form.effort.isEmpty && form.permissionMode == nil)
  #expect(form.harness == "b")
}

@Test func theFormKeepsAnAvailableHarnessAndOtherwiseTakesThePreferredOne() {
  let harnesses = [harness("a"), harness("b")]
  var form = NewPaneForm()
  form.keepOrChooseHarness(in: harnesses, preferredId: "b")
  #expect(form.harness == "b")
  form.keepOrChooseHarness(in: harnesses, preferredId: "a")
  #expect(form.harness == "b")
  form.model = "m"
  form.keepOrChooseHarness(in: [harness("b", available: false), harness("a")], preferredId: nil)
  #expect(form.harness == "a")
  #expect(form.model.isEmpty)
  form.keepOrChooseHarness(in: [], preferredId: nil)
  #expect(form.harness == "a")
}

@Test func theAgentLabelPrefersTheModelThenTheHarness() {
  let harnesses = [harness("a", name: "Agent A")]
  var form = NewPaneForm()
  #expect(form.agentLabel(harnesses: harnesses, catalogue: nil) == "Choose agent")
  form.harness = "a"
  #expect(form.agentLabel(harnesses: harnesses, catalogue: nil) == "Agent A")
  form.model = "m1"
  let catalogue = AgentCatalogue(models: [ModelInfo(id: "m1", name: "Model One")])
  #expect(form.agentLabel(harnesses: harnesses, catalogue: catalogue) == "Model One")
}

@Test func availableHarnessReportsWhenAChosenAgentBecomesAvailable() {
  var form = NewPaneForm()
  #expect(form.availableHarness(in: [harness("a")]) == nil)
  form.chooseHarness("a")
  #expect(form.availableHarness(in: [harness("a", available: false)]) == nil)
  #expect(form.availableHarness(in: [harness("a", available: true)]) == "a")
  #expect(
    form.availableHarness(in: [harness("a", available: true), harness("b", available: true)])
      == "a")
  form.chooseHarness("b")
  #expect(form.availableHarness(in: [harness("a"), harness("b")]) == "b")
}

/// The requests an engine was sent.
@MainActor private final class Sent {
  var requests: [(RequestMethod, JsonValue)] = []
}

/// A client whose engine makes the workspace at `folder` and the pane "p1", and nothing else.
@MainActor private func creatingEngine(folder: String, name: String) -> (EngineClient, Sent) {
  let (client, sent) = (EngineClient(socket: "/tmp/new-pane-form.sock"), Sent())
  client.requestStub = { method, params in
    sent.requests.append((method, params))
    switch method {
    case .workspaceCreate:
      let workspace = Workspace(workspaceId: "w1", name: name, path: folder, layout: .object([:]))
      return try .object(["workspace": .encoded(workspace)])
    case .paneCreate: return .object(["paneId": .string("p1")])
    default: throw ClientFailure.invalidFrame
    }
  }
  return (client, sent)
}

@MainActor @Test func createPaneSendsTheFormsFolderHarnessAndChoices() async throws {
  let (client, sent) = creatingEngine(folder: "/Users/me/project", name: "project")
  var form = NewPaneForm(kind: .agent, directory: "/Users/me/project")
  form.harness = "h"
  form.model = "m"
  form.permissionMode = "plan"

  let paneId = try await client.createPane(form)

  #expect(paneId == "p1")
  #expect(sent.requests.map(\.0) == [.workspaceCreate, .paneCreate])
  let created = sent.requests[1].1
  #expect(created["workspaceId"].string == "w1")
  #expect(created["mode"].string == PaneMode.agent.rawValue)
  #expect(created["cwd"].string == "/Users/me/project")
  #expect(created["harness"].string == "h")
  #expect(created["model"].string == "m")
  #expect(created["effort"].string == nil)
  #expect(created["permissionMode"].string == "plan")
}

/// The first pane of a workspace made for it, the next one the arrangement places beside it, and one
/// made where no stage is known (a phone), whose size stays the engine's default.
@MainActor @Test func aNewTerminalStartsAtTheSizeOfThePlaceItWillHave() async throws {
  let (client, sent) = creatingEngine(folder: "/repo", name: "repo")
  let room = NewTerminalRoom(
    stage: PaneLayoutSize(width: 1_400, height: 900), sizing: PaneLayoutFixture.sizing,
    halo: PaneLayoutFixture.halo,
    cell: PaneLayoutFontMetric(characterWidth: 8, lineHeight: 17, pointSize: 13), scrollerWidth: 16)
  var form = NewPaneForm(kind: .terminal, directory: "/repo")
  func created() throws -> TerminalGrid {
    let request = try #require(sent.requests.last { $0.0 == .paneCreate }).1
    return try TerminalGrid(
      cols: #require(request["cols"].int), rows: #require(request["rows"].int))
  }

  _ = try await client.createPane(form, room: room)
  let first = try PaneLayoutFixture.workspace([.terminal])
  #expect(try room.grid(of: "\(PaneLayoutKind.terminal)-0", in: first) == created())

  client.panes = [PaneLayoutFixture.pane("p1", workspace: "w1", mode: .terminal)]
  _ = try await client.createPane(form, room: room)
  let second = try PaneLayoutFixture.workspace([.terminal, .terminal])
  #expect(try room.grid(of: "\(PaneLayoutKind.terminal)-1", in: second) == created())

  // A harness that runs in the terminal has the place of a shell.
  form.terminalHarness = "h"
  _ = try await client.createPane(form, room: room)
  #expect(try room.grid(of: "\(PaneLayoutKind.terminal)-1", in: second) == created())
  #expect(sent.requests.last?.1["harness"].string == "h")

  _ = try await client.createPane(form)
  #expect(sent.requests.last?.1["cols"].int == nil)
}

/// The cases of `contracts/vectors/new-pane-form.json`, which the desktop client passes as well.
private func vectorHarnesses(_ vector: JsonValue, _ item: JsonValue) throws -> [HarnessInfo] {
  try (item["harnesses"].array ?? []).compactMap(\.string).map {
    try vector["catalogue"][$0].decoded(HarnessInfo.self)
  }
}

@Test func theAgentFormSaysWhatTheSharedVectorSays() throws {
  let vector = try ContractVector.load("new-pane-form")
  let blockers = ContractVector.cases(vector, "blockers")
  #expect(blockers.count > 5)
  for item in blockers {
    var form = NewPaneForm(kind: .agent, directory: item["directory"].string ?? "")
    form.harness = item["harness"].string ?? ""
    switch item["promptBytes"].string {
    case "limit": form.prompt = String(repeating: "a", count: ProtocolLimits.promptBytes)
    case "limitPlusOne": form.prompt = String(repeating: "a", count: ProtocolLimits.promptBytes + 1)
    default: form.prompt = item["prompt"].string ?? ""
    }
    let expected: NewPaneBlocker? =
      switch item["blocker"].string {
      case "noFolder": .noFolder
      case "noAgent": .noAgent
      case "agentUnavailable": .agentUnavailable
      case "promptTooLong": .promptTooLong
      default: nil
      }
    let name = item["name"].string ?? ""
    #expect(form.blocker(harnesses: try vectorHarnesses(vector, item)) == expected, "\(name)")
  }
  for item in ContractVector.cases(vector, "firstPrompts") {
    var form = NewPaneForm()
    form.prompt = item["prompt"].string ?? ""
    #expect(form.firstPrompt == item["first"].string, "\(item["name"].string ?? "")")
  }
  for item in ContractVector.cases(vector, "keepOrChoose") {
    var form = NewPaneForm()
    form.harness = item["harness"].string ?? ""
    form.keepOrChooseHarness(
      in: try vectorHarnesses(vector, item), preferredId: item["preferred"].string)
    #expect(form.harness == item["expected"].string, "\(item["name"].string ?? "")")
  }
}

@Test func onlyAnAgentFormTakesTheKeyboardBackWhenItsPickerCloses() {
  #expect(NewPaneKind.agent.returnsFocusToPromptAfterPopover)
  #expect(!NewPaneKind.terminal.returnsFocusToPromptAfterPopover)
  #expect(!NewPaneKind.writing(.texts).returnsFocusToPromptAfterPopover)
}

@MainActor @Test func aFormThatFillsASlotCreatesItsPaneInThatWorkspaceWhateverTheFolder()
  async throws
{
  // The workspace is stored as `/private/tmp/loadtest`; the folder row may say it another way, or
  // name another folder altogether. Neither may make a workspace: the slot is in this one.
  for (kind, folder) in [
    (NewPaneKind.terminal, "/tmp/loadtest"), (.agent, "/private/tmp/loadtest/"),
    (.terminal, "/Users/me/elsewhere"),
  ] {
    let client = EngineClient(socket: "/tmp/new-pane-slot.sock")
    var seen: [(RequestMethod, JsonValue)] = []
    client.requestStub = { method, params in
      seen.append((method, params))
      guard method == .paneCreate else { throw ClientFailure.invalidFrame }
      return .object(["paneId": .string("p1")])
    }
    var form = NewPaneForm(kind: kind, directory: folder, workspaceId: "w1")
    form.harness = "h"

    let paneId = try await client.createPane(form)

    #expect(paneId == "p1")
    #expect(seen.map(\.0) == [.paneCreate], "\(folder)")
    #expect(seen[0].1["workspaceId"].string == "w1")
    #expect(seen[0].1["cwd"].string == folder)
  }
}

/// A Windows path is not absolute on this computer: read as one of its files, it would be resolved
/// against the folder the app runs in (contract 22, section 7).
@MainActor @Test func aRemoteEnginesFolderGoesBackToItAsItGaveIt() async throws {
  for (folder, name) in [
    (#"C:\Users\ana\my app"#, "my app"), (#"\\server\share\site"#, "site"),
    ("/home/ana/app", "app"),
  ] {
    for kind in [NewPaneKind.terminal, .agent, .writing(.texts)] {
      let (client, sent) = creatingEngine(folder: folder, name: name)
      client.remote = RemoteMachineState(scope: "m1")
      var form = NewPaneForm(kind: kind, directory: folder)
      form.harness = "h"
      form.title = "Notes"

      // The stub makes no document: only the folder's workspace is what a writing pane shows here.
      if case .writing = kind {
        await #expect(throws: ClientFailure.self) { try await client.createPane(form) }
      } else {
        #expect(try await client.createPane(form) == "p1")
        #expect(sent.requests.last?.1["cwd"].string == folder)
      }
      #expect(sent.requests.first?.0 == .workspaceCreate)
      #expect(sent.requests.first?.1["path"].string == folder)
      #expect(sent.requests.first?.1["name"].string == name)
    }
  }
}

@Test func aSplitPlaceholderFillsASlotAndANewPaneDoesNot() throws {
  let base = PaneLayoutTree.leaf(PaneLayoutLeaf(paneId: "a", kind: .terminal))
  let placeholder = PaneLayoutLeaf(paneId: "local", kind: .terminal)
  let split = PaneLayoutProvisionalInsertion(
    baseTree: base, placeholder: placeholder,
    placement: .split(anchorPaneId: "a", axis: .horizontal))
  let arranged = PaneLayoutProvisionalInsertion(
    baseTree: base, placeholder: placeholder, placement: .arranged(rule: .initialByType))
  #expect(split.fillsSlot)
  #expect(!arranged.fillsSlot)
}

/// The hint that names the shortcut to the message is drawn only where the text keeps its width
/// beside it, so the two are never drawn over each other.
@Test func aNarrowNewPanePromptGivesUpTheShortcutHint() {
  let room = PaneLayoutContentMetrics.newPanePromptTrailingInset
  let narrowest = PaneLayoutContentMetrics.newPaneHintTextWidth + room
  #expect(NewPanePromptLayout.shortcutHintRoom(fieldWidth: narrowest) == room)
  #expect(NewPanePromptLayout.shortcutHintRoom(fieldWidth: narrowest - 1) == nil)
  #expect(NewPanePromptLayout.shortcutHintRoom(fieldWidth: 0) == nil)
}

@MainActor @Test func aCreatingNewPaneFormSaysSoAndBlocksCloseUntilDone() {
  let form = NewPaneForm(kind: .terminal, directory: "/w")
  #expect(
    form.refusal(
      harnesses: [], engineAnswers: true, choosesFolders: true, submitting: true)
      == NewPaneForm.creatingText)
  let menu = PaneMenuAvailability(wait: { _ in })
  menu.open(.newPane)
  #expect(menu.canClose(.newPane))
  menu.setNewPaneCreating(true)
  #expect(!menu.canClose(.newPane))
  #expect(menu.canClose(.preferences))
  menu.setNewPaneCreating(false)
  #expect(menu.canClose(.newPane))
  menu.setNewPaneCreating(true)
  menu.close(.newPane)
  #expect(!menu.newPaneCreating)
}

@MainActor @Test func floatingMenuIgnoresModifiedKeysAndActsOnLiveChoices() {
  for code: UInt16 in [126, 125, 36, 76] {
    #expect(FloatingMenuKey(keyCode: code) != nil)
    #expect(FloatingMenuKey(keyCode: code, hasModifiers: true) == nil)
  }
  #if os(macOS)
    #expect(FloatingMenuKey.ignoredModifiers == [.command, .control, .option, .shift])
    #expect(FloatingMenuKey.ignoredModifiers.isDisjoint(with: [.numericPad, .function]))
  #endif
  var chosen: [String] = []
  let keyboard = FloatingMenuKeyboard(choices: [
    FloatingMenuChoice("old-a") { chosen.append("old-a") },
    FloatingMenuChoice("old-b") { chosen.append("old-b") },
  ])
  keyboard.setChoices([
    FloatingMenuChoice("new-a") { chosen.append("new-a") },
    FloatingMenuChoice("new-b") { chosen.append("new-b") },
    FloatingMenuChoice("new-c") { chosen.append("new-c") },
  ])
  keyboard.clampHighlight()
  keyboard.handle(.down)
  keyboard.handle(.choose)
  #expect(chosen == ["new-b"])
  keyboard.setChoices([FloatingMenuChoice("only") { chosen.append("only") }])
  keyboard.clampHighlight()
  #expect(keyboard.highlighted == 0)
  keyboard.handle(.choose)
  #expect(chosen == ["new-b", "only"])
}

@Test func theShortcutOfTheModeIsNoPaneCommand() {
  let shortcut = NewPaneForm.modeSwitchShortcut
  #expect(
    !PaneShortcut.allCases.contains {
      EditorShortcut(key: String($0.keyEquivalent.character), shift: true) == shortcut
    })
}
