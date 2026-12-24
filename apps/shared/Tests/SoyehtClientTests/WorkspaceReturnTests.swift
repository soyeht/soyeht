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
  client.selectWorkspace(try need(workspaces.first, "a workspace"))
  return client
}

@MainActor private func carryOut(_ step: JsonValue, on client: EngineClient) throws {
  try ContractVector.expectKeys(
    step,
    [
      "focus", "show", "close", "move", "to", "closeWorkspace", "reconnectWithout", "selected",
      "shown", "remembered",
    ], "a step")
  if let paneId = step["focus"].string {
    client.select(paneId)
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
    try reconnect(client, without: workspaceId)
  } else {
    throw ContractVectorError(description: "a step that does nothing: \(step)")
  }
}

/// The engine's answer to a new connection, which no longer lists `workspaceId`.
@MainActor private func reconnect(_ client: EngineClient, without workspaceId: String) throws {
  let workspaces = client.workspaces.filter { $0.workspaceId != workspaceId }
  let panes = client.panes.filter { $0.workspaceId != workspaceId }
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
      StateSnapshotResult(snapshotId: "s", cursor: "1", parts: UInt32(sections.count))))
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
    for (index, step) in ContractVector.cases(item, "steps").enumerated() {
      try carryOut(step, on: client)
      if let selected = said(step, "selected") {
        #expect(client.selectedPaneId == selected.string, "\(name), step \(index)")
      }
      if let shown = said(step, "shown") {
        #expect(client.shownWorkspaceId == shown.string, "\(name), step \(index)")
      }
      if step["remembered"].array != nil {
        let remembered = try ContractVector.strings(step["remembered"], "remembered")
        #expect(
          client.workspaceReturns.entries.keys.sorted() == remembered, "\(name), step \(index)")
      }
    }
  }
}

@MainActor private func twoWorkspaces() -> EngineClient {
  let client = EngineClient(socket: "/tmp/workspace-return.sock")
  for (id, workspace, mode) in [
    ("a1", "a", PaneMode.terminal), ("a2", "a", .agent), ("b1", "b", .terminal),
  ] {
    client.acceptPane(PaneLayoutFixture.pane(id, workspace: workspace, mode: mode))
  }
  return client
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

/// The Mac's close of the workspace on screen moves at once; the engine's answer changes nothing.
@MainActor @Test func leavingAWorkspaceOnlyMovesAWindowThatIsOnIt() {
  let client = twoWorkspaces()
  for id in ["a", "b"] {
    client.upsertWorkspace(
      Workspace(workspaceId: id, name: id, path: "/repo", layout: .object([:])))
  }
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

@MainActor @Test func aWorkspaceWithNoPaneLeavesTheSelection() {
  let client = twoWorkspaces()
  client.select("a2")
  client.selectWorkspace("empty")

  #expect(client.selectedPaneId == "a2")
  #expect(client.paneToReturnTo(in: "empty") == nil)
}
