import SoyehtProtocol
import Testing

@testable import SoyehtClient

@Test func closingATabActivatesThePreviousTabThenANeighbour() {
  let tabs = ["a", "b", "c", "d"]
  #expect(EditorTabPolicy.successor(closing: "c", tabs: tabs, history: ["c", "a", "d"]) == "a")
  #expect(EditorTabPolicy.successor(closing: "b", tabs: tabs, history: []) == "c")
  #expect(EditorTabPolicy.successor(closing: "d", tabs: tabs, history: ["d", "x"]) == "c")
  #expect(EditorTabPolicy.successor(closing: "a", tabs: ["a"], history: []) == nil)
}

@Test func tabCyclingWrapsBothWays() {
  let tabs = ["a", "b", "c"]
  #expect(EditorTabPolicy.cycled(from: "c", tabs: tabs, forward: true) == "a")
  #expect(EditorTabPolicy.cycled(from: "a", tabs: tabs, forward: false) == "c")
  #expect(EditorTabPolicy.cycled(from: "b", tabs: tabs, forward: true) == "c")
  #expect(EditorTabPolicy.cycled(from: nil, tabs: tabs, forward: false) == "c")
  #expect(EditorTabPolicy.cycled(from: "a", tabs: [], forward: true) == nil)
}

/// Past the last file the key goes to the next pane, when there is one to go to.
@Test func theTabKeyLeavesTheEditorOnlyWhenAnotherPaneTakesIt() {
  func shown(_ current: String?, _ tabs: [String], forward: Bool, leaves: Bool) -> String? {
    EditorTabPolicy.keyed(
      from: current, tabs: tabs, forward: forward, anotherPaneTakesKey: leaves)
  }
  let tabs = ["a", "b", "c"]
  #expect(shown("c", tabs, forward: true, leaves: true) == nil)
  #expect(shown("a", tabs, forward: false, leaves: true) == nil)
  #expect(shown("c", tabs, forward: true, leaves: false) == "a")
  #expect(shown("a", tabs, forward: false, leaves: false) == "c")
  for leaves in [true, false] {
    #expect(shown("b", tabs, forward: true, leaves: leaves) == "c")
    #expect(shown("b", tabs, forward: false, leaves: leaves) == "a")
    #expect(shown("a", tabs, forward: true, leaves: leaves) == "b")
    #expect(shown("a", ["a"], forward: true, leaves: leaves) == nil)
    #expect(shown("a", ["a"], forward: false, leaves: leaves) == nil)
    #expect(shown(nil, [], forward: true, leaves: leaves) == nil)
  }
}

@Test func dragReorderAndActivationFollowTheEngineOrder() {
  let tabs = ["a", "b", "c"]
  #expect(EditorTabPolicy.moved(tabs, paneId: "c", to: 0) == ["c", "a", "b"])
  #expect(EditorTabPolicy.moved(tabs, paneId: "a", to: 9) == ["b", "c", "a"])
  #expect(EditorTabPolicy.dropIndex(moving: "a", onto: "c", tabs: tabs) == 2)
  #expect(EditorTabPolicy.active(selected: "terminal", tabs: tabs, history: ["x", "b"]) == "b")
  #expect(EditorTabPolicy.active(selected: "c", tabs: tabs, history: ["b"]) == "c")
  #expect(EditorTabPolicy.recorded("b", in: ["a", "b", "c"]) == ["b", "a", "c"])
}

/// The strip scrolls when this changes, and only then.
@Test func theTabThatShowsIsBroughtIntoViewWhenItOrItsPlaceChanges() {
  let shown = ShownTab("c", in: ["a", "b", "c"])
  #expect(shown?.id == "c")
  // Another tab is selected, and a tab before the one that shows closes.
  #expect(ShownTab("b", in: ["a", "b", "c"]) != shown)
  #expect(ShownTab("c", in: ["b", "c"]) != shown)
  // A pane shows before the strip has its tab, which then comes.
  #expect(ShownTab("d", in: ["a", "b", "c"]) == nil)
  #expect(ShownTab(nil, in: ["a", "b", "c"]) == nil)
  #expect(ShownTab("d", in: ["a", "b", "c", "d"]) != nil)
  // A tab after it comes: a strip the person scrolled stays where it is.
  #expect(ShownTab("c", in: ["a", "b", "c", "d"]) == shown)
}

@Test func aPreviewEndsWithTheFirstEditAndOnlyAConflictAsksBeforeClosing() {
  let tab = EditorTab(
    paneId: "pane-a", fileId: "file-a", path: "a.rs", preview: true, previewRevision: "3")
  #expect(EditorTabPolicy.isPreview(tab, file: tabFile("a", revision: "3")))
  #expect(!EditorTabPolicy.isPreview(tab, file: tabFile("a", revision: "4")))
  #expect(!EditorTabPolicy.closeNeedsConfirmation(tabFile("a", revision: "3")))
  #expect(EditorTabPolicy.closeNeedsConfirmation(tabFile("a", revision: "3", conflicted: true)))
}

@MainActor @Test func theEditorDestinationShowsOnlyTheActiveTabInEngineOrder() throws {
  let client = EngineClient(socket: "/tmp/editor-tabs.sock")
  for name in ["a", "b", "c"] {
    client.upsertPane(tabPane(name))
    client.upsertEditor(tabFile(name, revision: "1"))
  }
  client.upsertPane(tabPane("shell", mode: .terminal))
  #expect(client.editorTabs(in: "workspace-1").map(\.paneId) == ["pane-a", "pane-b", "pane-c"])

  let ordered = EditorTabsUpdatedEvent(
    eventId: "1", at: "2026-10-01T12:00:00Z", workspaceId: "workspace-1",
    tabs: ["c", "a"].map {
      EditorTab(paneId: "pane-\($0)", fileId: "file-\($0)", path: "\($0).rs", preview: false)
    })
  try client.applyEditorEvent(.editorTabsUpdated, .encoded(ordered))
  #expect(client.editorTabs(in: "workspace-1").map(\.paneId) == ["pane-c", "pane-a", "pane-b"])

  client.activateEditorTab("pane-a")
  let shown = client.paneGridPanes(client.panes, mode: .editor)
  #expect(shown.map(\.paneId) == ["pane-a"])
  #expect(client.paneGridPanes(client.panes, mode: .terminal).map(\.paneId) == ["pane-shell"])
  // The agents grid shows the editor panes as one area too.
  #expect(
    client.paneGridPanes(client.panes, mode: nil).map(\.paneId) == ["pane-a", "pane-shell"])

  client.select("pane-shell")
  #expect(client.activeEditorPaneId(in: "workspace-1") == "pane-a")
  func press(forward: Bool) -> Bool {
    client.cycleEditorTab(in: "workspace-1", forward: forward, anotherPaneTakesKey: false)
  }
  #expect(press(forward: true))
  #expect(client.selectedPaneId == "pane-b")
  #expect(press(forward: true))
  #expect(client.selectedPaneId == "pane-c")
}

/// The keys walk through the files, out to the next pane, and back in to the file that showed.
@MainActor @Test func theTabKeysWalkThroughTheFilesAndOutToTheNextPane() throws {
  let client = EngineClient(socket: "/tmp/editor-tabs-out.sock")
  client.upsertWorkspace(
    Workspace(workspaceId: "workspace-1", name: "one", path: "/repo", layout: .object([:])))
  client.upsertPane(tabPane("shell", mode: .terminal))
  for name in ["a", "b"] {
    client.upsertPane(tabPane(name))
    client.upsertEditor(tabFile(name, revision: "1"))
  }
  func otherPane(forward: Bool, menu: Bool) -> String? {
    client.paneFocusTarget(
      forward ? .next : .previous, workspaceId: "workspace-1",
      viewport: PaneLayoutSize(width: 1_600, height: 900), sizing: PaneLayoutFixture.sizing,
      enabled: menu)
  }
  /// Shift+Command+] or [ in the window: the editor first, then the Pane menu when it is on.
  func press(forward: Bool, menu: Bool = true) -> String? {
    let target = otherPane(forward: forward, menu: menu)
    let inEditor = client.selectedPaneId != "pane-shell"
    if !inEditor
      || !client.cycleEditorTab(
        in: "workspace-1", forward: forward, anotherPaneTakesKey: target != nil)
    {
      client.select(target)
    }
    return client.selectedPaneId
  }
  client.activateEditorTab("pane-a")
  #expect(press(forward: true) == "pane-b")
  #expect(press(forward: true) == "pane-shell")
  #expect(press(forward: false) == "pane-b")
  #expect(press(forward: false) == "pane-a")
  #expect(press(forward: false) == "pane-shell")

  // With the Pane menu off nothing else takes the key, so the files go around.
  client.activateEditorTab("pane-b")
  #expect(otherPane(forward: true, menu: false) == nil)
  #expect(press(forward: true, menu: false) == "pane-a")
  // The same with no pane but the editor.
  client.removePane("pane-shell")
  client.activateEditorTab("pane-b")
  #expect(otherPane(forward: true, menu: true) == nil)
  #expect(press(forward: true) == "pane-a")
}

@MainActor @Test func aRenameEventMovesTheOpenFile() throws {
  let client = EngineClient(socket: "/tmp/editor-rename.sock")
  client.upsertPane(tabPane("a"))
  client.upsertEditor(tabFile("a", revision: "1"))
  var moved = tabFile("a", revision: "2")
  moved.path = "lib/a.rs"
  try client.applyEditorEvent(
    .projectEntryRenamed,
    .encoded(
      ProjectEntryRenamedEvent(
        eventId: "2", at: "2026-10-01T12:00:00Z", workspaceId: "workspace-1", from: "a.rs",
        to: "lib/a.rs", files: [moved])))
  #expect(client.editorFiles["file-a"]?.file.path == "lib/a.rs")
}

@MainActor @Test func aFailedTabMoveRevertsOnlyWhenNothingNewerChangedTheTabs() async throws {
  func makeClient() -> EngineClient {
    let client = EngineClient(socket: "/tmp/editor-move-revert.sock")
    for name in ["a", "b", "c"] {
      client.upsertPane(tabPane(name))
      client.upsertEditor(tabFile(name, revision: "1"))
    }
    return client
  }
  // Alone: refused move restores previous order and still throws.
  let idle = makeClient()
  idle.requestStub = { _, _ in throw ClientFailure.remote("internal_error", "refused") }
  await #expect(throws: ClientFailure.self) {
    try await idle.moveEditorTab(workspaceId: "workspace-1", paneId: "pane-c", to: 0)
  }
  #expect(idle.editorTabs(in: "workspace-1").map(\.paneId) == ["pane-a", "pane-b", "pane-c"])

  // Interrupted by an engine event, a closed tab, or a newer move: failed move keeps newer state.
  for change in ["event", "close", "move"] {
    let client = makeClient()
    let makeTabs = { (names: [String]) in
      names.map {
        EditorTab(paneId: "pane-\($0)", fileId: "file-\($0)", path: "\($0).rs", preview: false)
      }
    }
    var release: CheckedContinuation<JsonValue, Error>?
    client.requestStub = { _, _ in
      if release == nil {
        return try await withCheckedThrowingContinuation { release = $0 }
      }
      return try .encoded(
        EditorTabsListResult(workspaceId: "workspace-1", tabs: makeTabs(["b", "c", "a"])))
    }
    let first = Task {
      try await client.moveEditorTab(workspaceId: "workspace-1", paneId: "pane-c", to: 0)
    }
    while release == nil { await Task.yield() }
    #expect(client.editorTabs(in: "workspace-1").map(\.paneId) == ["pane-c", "pane-a", "pane-b"])
    if change == "event" {
      let event = EditorTabsUpdatedEvent(
        eventId: "9", at: "2026-10-01T12:00:00Z", workspaceId: "workspace-1",
        tabs: makeTabs(["b", "a", "c"]))
      try client.applyEditorEvent(.editorTabsUpdated, .encoded(event))
    } else if change == "close" {
      client.removePane("pane-a")
    } else {
      try await client.moveEditorTab(workspaceId: "workspace-1", paneId: "pane-b", to: 0)
    }
    let beforeFail = client.editorTabs(in: "workspace-1").map(\.paneId)
    release?.resume(throwing: ClientFailure.remote("internal_error", "refused"))
    await #expect(throws: ClientFailure.self) { try await first.value }
    #expect(client.editorTabs(in: "workspace-1").map(\.paneId) == beforeFail, "\(change)")
  }
}

private func tabPane(_ name: String, mode: PaneMode = .editor) -> Pane {
  Pane(
    paneId: "pane-\(name)", workspaceId: "workspace-1", name: name, cwd: "/repo", mode: mode,
    state: .idle, source: .protocol, confidence: 1, phrase: name, generation: 1, cols: 80,
    rows: 24, record: false)
}

private func tabFile(_ name: String, revision: String, conflicted: Bool = false) -> FileDocument {
  FileDocument(
    fileId: "file-\(name)", paneId: "pane-\(name)", workspaceId: "workspace-1",
    path: "\(name).rs", language: .rust, revision: revision, diskRevision: "1", lineCount: 1,
    byteCount: "1", dirty: conflicted, conflicted: conflicted, watching: true)
}

private func editorTabs(_ names: [String]) -> [EditorTab] {
  names.map {
    EditorTab(paneId: "pane-\($0)", fileId: "file-\($0)", path: "\($0).rs", preview: false)
  }
}

/// The answer says b, a. What came meanwhile is newer: another order, a closed workspace or a new
/// connection.
@MainActor
@Test(arguments: [
  ("move", "event"), ("move", "close"), ("load", "event"), ("load", "close"), ("load", "reconnect"),
])
func aLateAnswerAboutTheTabsIsDropped(call: String, meanwhile: String) async throws {
  let id = "workspace-1"
  let client = EngineClient(socket: "/tmp/editor-tabs-late.sock")
  client.upsertWorkspace(
    Workspace(workspaceId: id, name: "one", path: "/repo", layout: .object([:])))
  client.connectionRevision = 1
  for name in ["a", "b"] {
    client.upsertPane(tabPane(name))
    client.upsertEditor(tabFile(name, revision: "1"))
  }
  var answer: CheckedContinuation<JsonValue, Error>?
  client.requestStub = { _, _ in try await withCheckedThrowingContinuation { answer = $0 } }
  let asked = Task {
    if call == "move" {
      try await client.moveEditorTab(workspaceId: id, paneId: "pane-b", to: 0)
    } else {
      try await client.loadEditorTabs(workspaceId: id)
    }
  }
  while answer == nil { await Task.yield() }
  switch meanwhile {
  case "event":
    let newer = EditorTabsUpdatedEvent(
      eventId: "10", at: "2026-10-01T12:00:00Z", workspaceId: id, tabs: editorTabs(["a", "b"]))
    try client.applyEditorEvent(.editorTabsUpdated, .encoded(newer))
  case "close": client.applyWorkspaceClosed(.object(["workspaceId": .string(id)]))
  default: client.connectionRevision = 2
  }
  answer?.resume(
    returning: try .encoded(
      EditorTabsListResult(workspaceId: id, tabs: editorTabs(["b", "a"]))))
  try await asked.value
  let expected = meanwhile == "event" ? ["pane-a", "pane-b"] : nil
  #expect(client.editorWorkspace.tabs[id]?.map(\.paneId) == expected)
}

@MainActor @Test func aDroppedConnectionsTabLoadFailureDoesNotClearTheNewConnection() async {
  let client = EngineClient(socket: "/tmp/editor-load-reconnect.sock")
  client.upsertWorkspace(
    Workspace(workspaceId: "workspace-1", name: "one", path: "/repo", layout: .object([:])))
  client.connected = true
  client.connectionRevision = 1
  var calls = 0
  var firstGate: CheckedContinuation<JsonValue, Error>?
  client.requestStub = { _, _ in
    calls += 1
    if calls == 1 { return try await withCheckedThrowingContinuation { firstGate = $0 } }
    return try .encoded(
      EditorTabsListResult(workspaceId: "workspace-1", tabs: editorTabs(["a", "b"])))
  }

  let stale = Task { await client.loadEditorTabsIfNeeded(workspaceId: "workspace-1") }
  while firstGate == nil { await Task.yield() }

  client.connectionRevision = 2
  await client.loadEditorTabsIfNeeded(workspaceId: "workspace-1")
  #expect(client.editorWorkspace.tabs["workspace-1"]?.map(\.paneId) == ["pane-a", "pane-b"])

  firstGate?.resume(throwing: ClientFailure.disconnected)
  await stale.value
  #expect(client.editorWorkspace.tabsConnection["workspace-1"] == 2)

  await client.loadEditorTabsIfNeeded(workspaceId: "workspace-1")
  #expect(calls == 2)
}

@MainActor @Test func latestTaskDropsSupersededAndCancelledAnswersWithoutReporting() async {
  let slot = LatestTask()
  var applied: [String] = []
  var failed: [String] = []
  var firstGate: CheckedContinuation<String, Error>?
  var secondGate: CheckedContinuation<String, Error>?

  slot.run(
    { try await withCheckedThrowingContinuation { firstGate = $0 } },
    then: { applied.append($0) },
    onFailure: { failed.append($0.localizedDescription) })
  while firstGate == nil { await Task.yield() }

  // A newer run supersedes the first; even a late error from the first is ignored.
  slot.run(
    { try await withCheckedThrowingContinuation { secondGate = $0 } },
    then: { applied.append($0) },
    onFailure: { failed.append($0.localizedDescription) })
  while secondGate == nil { await Task.yield() }
  firstGate?.resume(throwing: ClientFailure.remote("internal_error", "stale"))
  secondGate?.resume(returning: "newer")
  for _ in 0..<6 { await Task.yield() }
  #expect(applied == ["newer"])
  #expect(failed.isEmpty)

  // Cancelling drops a late success as well as a late failure.
  var thirdGate: CheckedContinuation<String, Error>?
  slot.run(
    { try await withCheckedThrowingContinuation { thirdGate = $0 } },
    then: { applied.append($0) },
    onFailure: { failed.append($0.localizedDescription) })
  while thirdGate == nil { await Task.yield() }
  slot.cancel()
  thirdGate?.resume(returning: "late")
  for _ in 0..<6 { await Task.yield() }
  #expect(applied == ["newer"])
  #expect(failed.isEmpty)

  // A non-cancelled failure still reports.
  slot.run(
    { throw ClientFailure.remote("internal_error", "boom") },
    then: { (_: Void) in },
    onFailure: { failed.append($0.localizedDescription) })
  for _ in 0..<6 { await Task.yield() }
  #expect(failed.count == 1)
}
