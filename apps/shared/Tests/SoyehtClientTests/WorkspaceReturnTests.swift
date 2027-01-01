import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

/// A client that has the workspaces and panes of the case and shows its first workspace.
@MainActor private func opened(_ item: JsonValue) throws -> EngineClient {
  let client = EngineClient(socket: "/tmp/workspace-return.sock")
  let workspaces = try ContractVector.strings(item["workspaces"], "workspaces")
  for id in workspaces {
    client.upsertWorkspace(
      Workspace(workspaceId: id, name: id, path: "/repo", layout: .object([:])))
  }
  for held in ContractVector.cases(item, "panes") {
    let id = try need(held["id"].string, "pane id")
    let workspace = try need(held["workspace"].string, "pane workspace")
    let mode = try need(held["mode"].string.flatMap(PaneMode.init(rawValue:)), "pane mode")
    client.acceptPane(PaneLayoutFixture.pane(id, workspace: workspace, mode: mode))
  }
  listTabs(of: client)
  client.selectWorkspace(try need(workspaces.first, "a workspace"))
  return client
}

/// Lists the editor panes of each workspace as its tabs, in order, as the engine does.
@MainActor private func listTabs(of client: EngineClient) {
  for id in client.workspaces.map(\.workspaceId) {
    client.editorWorkspace.tabs[id] = client.panes(in: id).filter { $0.mode == .editor }.map {
      EditorTab(paneId: $0.paneId, fileId: $0.paneId, path: $0.paneId, preview: false)
    }
  }
}

/// `asked` is the workspace on screen when the last request for a pane was made.
@MainActor private func carryOut(
  _ step: JsonValue, on client: EngineClient, asked: inout String?
) throws {
  try ContractVector.expectKeys(
    step,
    [
      "focus", "show", "close", "move", "to", "closeWorkspace", "reconnectWithout", "reconnect",
      "engineFocus", "ask", "answer", "selected", "shown", "remembered",
    ], "a step")
  if step["ask"].bool == true {
    asked = client.shownWorkspaceId
  } else if let paneId = step["answer"].string {
    let pane = try need(client.pane(paneId), "the pane the answer names")
    client.selectAnswered(paneId, in: pane.workspaceId, askedFrom: asked)
  } else if let gone = step["reconnect"].array {
    let ids = Set(gone.compactMap(\.string))
    try reconnect(
      client, panes: client.panes.filter { !ids.contains($0.paneId) },
      engineFocus: step["engineFocus"].string.map { ClientFocus(paneId: $0) })
  } else if let paneId = step["focus"].string {
    if client.pane(paneId)?.mode == .editor {
      client.activateEditorTab(paneId)
    } else {
      client.select(paneId)
    }
  } else if let workspaceId = step["show"].string {
    client.selectWorkspace(workspaceId)
  } else if let paneId = step["close"].string {
    client.removePane(paneId)
  } else if let paneId = step["move"].string {
    let pane = try need(client.pane(paneId), "the pane to move")
    let target = try need(step["to"].string, "where it moves")
    client.acceptPane(PaneLayoutFixture.pane(paneId, workspace: target, mode: pane.mode))
  } else if let workspaceId = step["closeWorkspace"].string {
    for pane in client.panes(in: workspaceId) { client.removePane(pane.paneId) }
    client.applyWorkspaceClosed(.object(["workspaceId": .string(workspaceId)]))
  } else if let workspaceId = step["reconnectWithout"].string {
    try reconnect(
      client, workspaces: client.workspaces.filter { $0.workspaceId != workspaceId },
      panes: client.panes.filter { $0.workspaceId != workspaceId })
  } else {
    throw ContractVectorError(description: "a step that does nothing: \(step)")
  }
}

/// The engine's answer to a new connection, which lists these.
@MainActor private func reconnect(
  _ client: EngineClient, workspaces: [Workspace]? = nil, panes: [Pane],
  engineFocus: ClientFocus? = nil
) throws {
  let workspaces = workspaces ?? client.workspaces
  let sections: [(SnapshotSection, JsonValue)] = [
    (.workspaces, .array(try workspaces.map { try .encoded($0) })),
    (.panes, .array(try panes.map { try .encoded($0) })),
  ]
  for (index, section) in sections.enumerated() {
    let part = StateSnapshotPartEvent(
      snapshotId: "s", index: UInt32(index), of: UInt32(sections.count), section: section.0,
      data: section.1)
    try client.receive(
      message: .object([
        "jsonrpc": .string("2.0"), "method": .string(EventName.stateSnapshotPart.rawValue),
        "params": try .encoded(part),
      ]))
  }
  try client.applySnapshot(
    .encoded(
      StateSnapshotResult(
        snapshotId: "s", cursor: "1", parts: UInt32(sections.count),
        focus: engineFocus)))
}

/// The value under `key`, or `nil` when the step does not say. A `null` says there is none.
private func said(_ step: JsonValue, _ key: String) -> JsonValue? {
  if case .object(let fields) = step { fields[key] } else { nil }
}

/// The cases of `contracts/vectors/workspace-return.json`, which the Windows and Linux app passes
/// as well.
@MainActor @Test func comingBackToAWorkspaceSelectsThePaneLeftAsTheVectorSays() throws {
  let vector = try ContractVector.load("workspace-return")
  for item in ContractVector.cases(vector, "cases") {
    let name = try need(item["name"].string, "a case name")
    let client = try opened(item)
    var asked: String?
    for (index, step) in ContractVector.cases(item, "steps").enumerated() {
      try carryOut(step, on: client, asked: &asked)
      if let selected = said(step, "selected") {
        #expect(client.selectedPaneId == selected.string, "\(name), step \(index)")
      }
      if let shown = said(step, "shown") {
        #expect(client.shownWorkspaceId == shown.string, "\(name), step \(index)")
      }
      if step["remembered"].array != nil {
        let remembered = try ContractVector.strings(step["remembered"], "remembered")
        let held = client.workspaceReturns.entries.filter { $0.value.paneId != nil }
        #expect(held.keys.sorted() == remembered, "\(name), step \(index)")
      }
    }
  }
}

@MainActor private func twoWorkspaces() -> EngineClient {
  let client = EngineClient(socket: "/tmp/workspace-return.sock")
  addTwoWorkspaces(to: client)
  return client
}

@MainActor private func addTwoWorkspaces(to client: EngineClient) {
  for id in ["a", "b", "empty"] {
    client.upsertWorkspace(
      Workspace(workspaceId: id, name: id, path: "/repo", layout: .object([:])))
  }
  for (id, workspace, mode) in [
    ("a1", "a", PaneMode.terminal), ("a2", "a", .agent), ("b1", "b", .terminal),
  ] {
    client.acceptPane(PaneLayoutFixture.pane(id, workspace: workspace, mode: mode))
  }
}

/// The engine names the workspace alone when the one in front has no pane.
@MainActor @Test func aFirstConnectionOpensOnTheEmptyWorkspaceInFront() throws {
  let held = twoWorkspaces()
  let client = EngineClient(socket: "/tmp/workspace-return.sock")

  try reconnect(
    client, workspaces: held.workspaces, panes: held.panes,
    engineFocus: ClientFocus(workspaceId: "empty"))

  #expect(client.shownWorkspaceId == "empty")
  #expect(client.selectedPaneId == nil)
}

/// A phone drops its lists with the connection, and may fail to connect more than once.
@MainActor @Test func aPhoneWhoseWorkspaceWasClosedWhileAwayGoesToItsNeighbour() throws {
  let client = EngineClient(
    credential: DeviceCredential(
      engineId: "engine", deviceId: "device",
      address: try #require(URL(string: "ws://100.64.0.1:8291")), token: "token",
      key: Data(repeating: 0, count: 32), engineKey: Data(repeating: 1, count: 32)))
  addTwoWorkspaces(to: client)
  let held = (workspaces: client.workspaces, panes: client.panes)
  client.selectWorkspace("b")
  client.disconnect()
  client.disconnect()

  try reconnect(
    client, workspaces: held.workspaces.filter { $0.workspaceId != "b" },
    panes: held.panes.filter { $0.workspaceId != "b" })

  #expect(client.shownWorkspaceId == "empty")
}

/// One record holds both: the pane left, and the agent page context goes to while the person is
/// on another kind of pane.
@MainActor @Test func theAgentLastUsedStaysWhileAnotherPaneIsTheOneLeft() {
  let client = twoWorkspaces()
  client.acceptPane(PaneLayoutFixture.pane("a3", workspace: "a", mode: .agent))
  client.select("a3")
  client.select("a1")

  #expect(client.preferredAgentPane(in: "a")?.paneId == "a3")
  #expect(client.paneToReturnTo(in: "a")?.paneId == "a1")

  client.removePane("a3")

  #expect(client.preferredAgentPane(in: "a")?.paneId == "a2")
  #expect(client.paneToReturnTo(in: "a")?.paneId == "a1")
}

/// A pane the person opened can be selected before the engine's event about it arrives.
@MainActor @Test func aPaneSelectedBeforeItArrivesIsTheOneLeft() {
  let client = twoWorkspaces()
  client.select("a4")
  client.acceptPane(PaneLayoutFixture.pane("a4", workspace: "a", mode: .terminal))
  client.selectWorkspace("b")
  client.selectWorkspace("a")

  #expect(client.selectedPaneId == "a4")
}

/// A tab of a stack of panes is a selection like any pane: the stack shows it on the return.
@MainActor @Test func comingBackToAWorkspaceShowsTheTabLeftInItsStack() {
  let client = twoWorkspaces()
  let rect = PaneLayoutRect(size: PaneLayoutSize(width: 0, height: 0))
  let stack = PaneLayoutTabGroup(paneIds: ["a1", "a2"], stripRect: rect, paneRect: rect)
  client.select("a2")

  client.selectWorkspace("b")
  client.selectWorkspace("a")

  #expect(stack.shownPaneId(selected: client.selectedPaneId) == "a2")
}

/// Two workspaces, the first with three files in tabs.
@MainActor private func threeTabs() -> EngineClient {
  let client = twoWorkspaces()
  for id in ["e1", "e2", "e3"] {
    client.acceptPane(PaneLayoutFixture.pane(id, workspace: "a", mode: .editor))
  }
  listTabs(of: client)
  return client
}

/// Three files in tabs, the third shown: the return shows it, and the keyboard is on it.
@MainActor @Test func comingBackToAWorkspaceShowsTheEditorTabLeft() {
  let client = threeTabs()
  client.activateEditorTab("e3")

  client.selectWorkspace("b")
  client.selectWorkspace("a")

  #expect(client.selectedPaneId == "e3")
  #expect(client.layoutPanes(client.panes(in: "a")).map(\.paneId) == ["a1", "a2", "e3"])
}

/// Reconnecting after the front editor tab closed remotely stays on the successor tab.
@MainActor @Test func reconnectingWithoutTheFrontEditorTabKeepsFocusInTheEditor() throws {
  let client = threeTabs()
  client.selectWorkspace("a")
  client.activateEditorTab("e2")
  client.activateEditorTab("e3")

  try reconnect(client, panes: client.panes.filter { $0.paneId != "e3" })

  #expect(client.shownWorkspaceId == "a")
  #expect(client.selectedPaneId == "e2")
}

/// The Mac's close of the workspace on screen moves at once; the engine's answer changes nothing.
@MainActor @Test func leavingAWorkspaceOnlyMovesAWindowThatIsOnIt() {
  let client = twoWorkspaces()
  client.select("a2")

  client.leaveWorkspace("b")
  #expect(client.shownWorkspaceId == "a")
  #expect(client.selectedPaneId == "a2")

  client.leaveWorkspace("a")
  #expect(client.shownWorkspaceId == "b")
  #expect(client.selectedPaneId == "b1")
  client.showWorkspace("gone")
  #expect(client.shownWorkspaceId == "b")
}

/// The Mac leaves a workspace before the engine has removed its panes.
@MainActor @Test func leavingForAWorkspaceWithNoPaneSelectsNoneAtOnce() {
  let client = twoWorkspaces()
  client.removePane("b1")
  client.select("a2")

  client.leaveWorkspace("a")

  #expect(client.shownWorkspaceId == "b")
  #expect(client.selectedPaneId == nil)
}

/// Waits for what `perform` runs after the engine's answer.
@MainActor private func answered(_ done: () -> Bool) async {
  for _ in 0..<1000 where !done() { await Task.yield() }
}

/// A late answer left the window on `b` and kept `paneId` for the return to `a`.
@MainActor private func expectKeptForTheReturn(_ paneId: String, on client: EngineClient) {
  #expect(client.shownWorkspaceId == "b")
  #expect(client.selectedPaneId == "b1")
  client.selectWorkspace("a")
  #expect(client.selectedPaneId == paneId)
}

@MainActor @Test func aDispatchedPaneThatArrivesLateDoesNotPullTheWindow() async {
  let client = twoWorkspaces()
  client.select("a1")
  let task = TaskRecord(
    workspaceId: "a", taskId: "WS-1", title: "Title", description: "", mustNotChange: "",
    state: .todo, priority: .high, dependencies: [], currentAttempt: 0, prContract: false,
    createdAt: "2026-09-12T00:00:00Z", createdBy: "you", version: 1, phrase: "")
  client.requestStub = { method, _ in
    guard method == .taskDispatch else { return .object([:]) }
    client.selectWorkspace("b")
    return try .encoded(TaskDispatchResult(task: task, paneId: "a2", attempt: 1, resumed: false))
  }

  client.dispatchTask(task)
  await answered { client.workspaceReturns.entries["a"]?.paneId == "a2" }

  expectKeptForTheReturn("a2", on: client)
}

@MainActor @Test func aSignInTerminalThatArrivesLateDoesNotPullTheWindow() async {
  let client = twoWorkspaces()
  client.select("a2")
  client.requestStub = { method, _ in
    guard method == .paneAuthStart else { return .object([:]) }
    client.selectWorkspace("b")
    return try .encoded(PaneAuthStartResult(paneId: "a2", terminalPaneId: "a9"))
  }

  client.startAgentAuthentication("a2", methodId: nil)
  await answered { client.workspaceReturns.entries["a"]?.paneId == "a9" }
  client.acceptPane(PaneLayoutFixture.pane("a9", workspace: "a", mode: .terminal))

  expectKeptForTheReturn("a9", on: client)
}

@MainActor @Test func aNewPaneThatArrivesLateDoesNotPullTheWindow() async throws {
  let client = twoWorkspaces()
  client.select("a1")
  client.requestStub = { method, _ in
    guard method == .paneCreate else { return .object([:]) }
    client.selectWorkspace("b")
    return try .encoded(PaneCreateResult(paneId: "a9"))
  }

  _ = try await client.createTerminalPane(directory: "/repo", workspaceId: "a")
  client.acceptPane(PaneLayoutFixture.pane("a9", workspace: "a", mode: .terminal))

  expectKeptForTheReturn("a9", on: client)
}
