import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private let sizing = PaneLayoutFixture.sizing

private func pane(_ id: String, mode: PaneMode = .terminal, cwd: String = "/repo") -> Pane {
  var pane = PaneLayoutFixture.pane(id, workspace: "w1", mode: mode)
  pane.cwd = cwd
  return pane
}

/// The cases of `contracts/vectors/pane-split.json`, which the desktop client passes too.
@Test func aSplitOpensWhatTheSharedCasesSay() throws {
  let vector = try ContractVector.load("pane-split")
  for entry in ContractVector.cases(vector, "cases") {
    try ContractVector.expectKeys(entry, ["name", "place", "pane", "opens"], "a split case")
    let name = try need(entry["name"].string, "name")
    let source = entry["pane"]
    try ContractVector.expectKeys(
      source, ["mode", "harness", "url", "private", "projectPath"], name)
    let mode = try need(source["mode"].string.flatMap(PaneMode.init(rawValue:)), name)
    var anchor = pane("a", mode: mode)
    anchor.url = source["url"].string
    anchor.incognito = source["private"].bool
    anchor.projectPath = source["projectPath"].string
    anchor.agent = source["harness"].string.map {
      AgentSession(
        harness: $0, version: "1", fingerprint: "f", options: [], authMethods: [], queue: [],
        draft: false, role: .worker)
    }
    let place = try need(entry["place"].string.flatMap(WorkspaceDestination.init), name)
    let expected = try opened(entry["opens"], name)
    #expect(PaneSplitPolicy.kind(splitting: anchor, in: place) == expected, "\(name)")
  }
}

private func opened(_ expected: JsonValue, _ name: String) throws -> PaneSplitKind {
  try ContractVector.expectKeys(expected, ["kind", "harness", "url", "private"], name)
  switch expected["kind"].string {
  case "terminal": return .terminal
  case "agent": return .agent(harness: try need(expected["harness"].string, name))
  case "web":
    return .web(
      url: expected["url"].string, incognito: try need(expected["private"].bool, name))
  default: throw ContractVectorError(description: "\(name) opens no known kind")
  }
}

/// The Mac alone asks: its case is not in the shared file.
@Test func aWritingPaneAsksForItsCompanion() {
  #expect(PaneSplitPolicy.kind(splitting: pane("a", mode: .writing)) == .chooser)
}

@Test func theNewPaneStartsInTheSourcePanesFolderElseTheWorkspaces() {
  #expect(
    PaneSplitPolicy.directory(of: pane("a", cwd: "/repo/sub"), workspacePath: "/repo")
      == "/repo/sub")
  #expect(PaneSplitPolicy.directory(of: pane("a", cwd: ""), workspacePath: "/repo") == "/repo")
  #expect(PaneSplitPolicy.directory(of: pane("a", cwd: ""), workspacePath: "") == nil)
  #expect(PaneSplitPolicy.directory(of: pane("a", cwd: ""), workspacePath: nil) == nil)
}

/// A client whose engine is a stub that makes panes `n1`, `n2`, ... and stores the layout.
@MainActor private func splitClient(
  workspacePath: String, panes: [Pane], seen: Seen
) -> EngineClient {
  let client = EngineClient(socket: "/tmp/pane-split.sock")
  let workspace = Workspace(
    workspaceId: "w1", name: "loadtest", path: workspacePath, layout: .object([:]))
  client.requestStub = { method, params in
    seen.calls.append((method, params))
    switch method {
    case .paneCreate:
      seen.created += 1
      let id = "n\(seen.created)"
      let mode = params["mode"].string.flatMap(PaneMode.init(rawValue:))
      client.panes.append(pane(id, mode: mode ?? .terminal))
      return .object(["paneId": .string(id)])
    case .workspaceLayoutSet:
      seen.layoutSets += 1
      var stored = workspace
      stored.layout = params["layout"]
      return try .object(["workspace": .encoded(stored)])
    default: throw ClientFailure.invalidFrame
    }
  }
  client.upsertWorkspace(workspace)
  client.panes = panes
  client.paneLayouts.synchronize(
    workspaceId: "w1", confirmed: client.paneLayoutState(for: workspace))
  return client
}

@MainActor private final class Seen {
  var layoutSets = 0
  var calls: [(RequestMethod, JsonValue)] = []
  var created = 0
  func requests(_ method: RequestMethod) -> [JsonValue] {
    calls.filter { $0.0 == method }.map(\.1)
  }
}

/// Waits for the layout the split stores, which the controller persists in the background.
@MainActor private func storedLayout(_ seen: Seen) async -> JsonValue? {
  await settle { seen.layoutSets > 0 && !seen.requests(.workspaceLayoutSet).isEmpty }
  return seen.requests(.workspaceLayoutSet).last
}

@MainActor @Test func aSplitMakesTheShellInTheSameWorkspaceAndFolderWhateverTheSpelling()
  async throws
{
  // Foundation reads `/private/tmp/x` as `/tmp/x`; the workspace is stored as it was made.
  let seen = Seen()
  let client = splitClient(
    workspacePath: "/private/tmp/loadtest", panes: [pane("a", cwd: "/private/tmp/loadtest")],
    seen: seen)

  let created = try await client.split("a", axis: .horizontal, sizing: sizing)

  #expect(created == "n1")
  #expect(seen.requests(.workspaceCreate).isEmpty)
  let request = try #require(seen.requests(.paneCreate).first)
  #expect(request["workspaceId"].string == "w1")
  #expect(request["mode"].string == PaneMode.terminal.rawValue)
  #expect(request["cwd"].string == "/private/tmp/loadtest")
  #expect(client.selectedPaneId == "n1")
  let tree = try #require(await storedTree(seen, client))
  #expect(tree.paneIdsInCanonicalOrder == ["a", "n1"])
}

/// The shell must start at the width of its own half: what it writes first is kept in the history.
@MainActor @Test func aSplitStartsTheShellAtTheSizeItsHalfIsThenLaidOutAt() async throws {
  let room = NewTerminalRoom(
    stage: PaneLayoutSize(width: 1_400, height: 900), sizing: sizing,
    halo: PaneLayoutFixture.halo,
    cell: PaneLayoutFontMetric(characterWidth: 8, lineHeight: 17, pointSize: 13), scrollerWidth: 16)
  var sizes: [TerminalGrid] = []
  for axis in [PaneLayoutAxis.horizontal, .vertical] {
    let seen = Seen()
    let client = splitClient(workspacePath: "/repo", panes: [pane("a")], seen: seen)

    try await client.split("a", axis: axis, sizing: sizing, room: room)

    let request = try #require(seen.requests(.paneCreate).first)
    let sent = try TerminalGrid(
      cols: #require(request["cols"].int), rows: #require(request["rows"].int))
    let tree = try #require(await storedTree(seen, client))
    #expect(try room.grid(of: "n1", in: tree) == sent)
    sizes.append(sent)
  }
  #expect(sizes[0].cols < sizes[1].cols)
  #expect(sizes[0].rows > sizes[1].rows)
}

@MainActor @Test func aSplitOfARemoteWindowsPaneStartsInItsFolderAsTheEngineGaveIt() async throws {
  let folder = #"C:\Users\ana\app"#
  for mode in [PaneMode.terminal, .agent] {
    let seen = Seen()
    var anchor = pane("a", mode: mode, cwd: folder)
    if mode == .agent {
      anchor.agent = AgentSession(
        harness: "h", version: "1", fingerprint: "f", options: [], authMethods: [], queue: [],
        draft: false, role: .worker)
    }
    let client = splitClient(workspacePath: folder, panes: [anchor], seen: seen)
    client.remote = RemoteMachineState(scope: "m1")

    try await client.split("a", axis: .horizontal, sizing: sizing)

    #expect(seen.requests(.workspaceCreate).isEmpty)
    #expect(seen.requests(.paneCreate).first?["cwd"].string == folder)
  }
}

@MainActor @Test func splittingAnAgentOpensAnAgentOfTheSameHarnessInTheSameWorkspace() async throws
{
  let seen = Seen()
  var agent = pane("a", mode: .agent, cwd: "/private/tmp/loadtest")
  agent.agent = AgentSession(
    harness: "claude", version: "1", fingerprint: "f", options: [], authMethods: [], queue: [],
    draft: false, role: .worker)
  let client = splitClient(workspacePath: "/private/tmp/loadtest", panes: [agent], seen: seen)

  _ = try await client.split("a", axis: .vertical, sizing: sizing)

  #expect(seen.requests(.workspaceCreate).isEmpty)
  let request = try #require(seen.requests(.paneCreate).first)
  #expect(request["workspaceId"].string == "w1")
  #expect(request["mode"].string == PaneMode.agent.rawValue)
  #expect(request["harness"].string == "claude")
  #expect(request["cwd"].string == "/private/tmp/loadtest")
}

@MainActor @Test func splittingInTheWebPlaceOpensAWebPaneNoAgentHasTouched() async throws {
  let seen = Seen()
  var page = pane("a", mode: .web)
  page.url = "https://example.test/page"
  page.incognito = true
  let client = splitClient(workspacePath: "/repo", panes: [page], seen: seen)
  client.webPanes["a"] = WebPaneView(
    agentDriving: true, drivingDomain: "example.test", agentHasDriven: true)

  let made = try await client.split("a", axis: .horizontal, sizing: sizing, in: .web)

  #expect(seen.requests(.paneCreate).count == 1)
  guard case .object(let request)? = seen.requests(.paneCreate).first else {
    Issue.record("no pane was asked for")
    return
  }
  #expect(request.keys.sorted() == ["idempotencyKey", "incognito", "mode", "url", "workspaceId"])
  #expect(request["mode"]?.string == PaneMode.web.rawValue)
  #expect(request["url"]?.string == "https://example.test/page")
  #expect(request["incognito"] == .bool(true))
  #expect(client.webPanes[made]?.agentDriving != true)
  #expect(client.webPanes[made]?.agentHasDriven != true)
  let tree = try #require(await storedTree(seen, client))
  #expect(tree.paneIdsInCanonicalOrder == ["a", made])
}

@MainActor @Test func aSplitPreservesConcurrentLayoutChangesMadeWhileCreatingThePane() async throws
{
  let seen = Seen()
  let client = splitClient(
    workspacePath: "/repo", panes: [pane("a"), pane("b")], seen: seen)
  let base = try #require(client.requestStub)
  client.requestStub = { method, params in
    if method == .paneCreate {
      let reordered = PaneLayoutTree.split(
        PaneLayoutSplit(
          axis: .vertical,
          children: [
            PaneLayoutBranch(weight: 2, tree: .leaf(PaneLayoutLeaf(paneId: "b", kind: .terminal))),
            PaneLayoutBranch(weight: 1, tree: .leaf(PaneLayoutLeaf(paneId: "a", kind: .terminal))),
          ]))
      try client.paneLayouts.commit(tree: reordered, workspaceId: "w1")
    }
    return try await base(method, params)
  }

  let created = try await client.split("a", axis: .horizontal, sizing: sizing)

  await settle { seen.layoutSets == 2 }
  let tree = try #require(await storedTree(seen, client))
  #expect(tree.paneIdsInCanonicalOrder == ["b", "a", created])
  guard case .split(let root) = tree else {
    Issue.record("expected vertical root split")
    return
  }
  #expect(root.axis == .vertical)
  #expect(root.children.map(\.weight) == [2, 1])
}

@MainActor @Test func aSplitDropsAClosedAnchorInsteadOfCommittingAStaleTree() async throws {
  for remaining in [[pane("b")], []] {
    let seen = Seen()
    let client = splitClient(workspacePath: "/repo", panes: [pane("a")] + remaining, seen: seen)
    let base = try #require(client.requestStub)
    client.requestStub = { method, params in
      if method == .paneCreate {
        client.panes.removeAll { $0.paneId == "a" }
      }
      return try await base(method, params)
    }

    let created = try await client.split("a", axis: .horizontal, sizing: sizing)

    let layout = try #require(await storedLayout(seen))
    let rawTree = try #require(PaneLayoutState(workspaceLayout: layout["layout"]).tree)
    #expect(rawTree.paneIdsInCanonicalOrder == remaining.map(\.paneId) + [created])
  }
}

@MainActor @Test func aWritingPaneIsNotSplitWithoutTheChooser() async throws {
  let seen = Seen()
  let client = splitClient(workspacePath: "/repo", panes: [pane("a", mode: .writing)], seen: seen)
  await #expect(throws: ClientFailure.self) {
    try await client.split("a", axis: .horizontal, sizing: sizing)
  }
  #expect(seen.requests(.paneCreate).isEmpty)
}

/// The tree six splits make: right, down, right, down, right, each of the shell the last one made.
@MainActor private func sixShells() async throws -> PaneLayoutTree {
  let seen = Seen()
  let client = splitClient(workspacePath: "/repo", panes: [pane("a")], seen: seen)
  var anchor = "a"
  for axis: PaneLayoutAxis in [.horizontal, .vertical, .horizontal, .vertical, .horizontal] {
    seen.layoutSets = 0
    anchor = try await client.split(anchor, axis: axis, sizing: sizing)
    _ = await storedLayout(seen)
  }
  #expect(seen.requests(.workspaceCreate).isEmpty)
  #expect(seen.requests(.paneCreate).allSatisfy { $0["workspaceId"].string == "w1" })
  return try #require(await storedTree(seen, client))
}

/// Every pane the board draws keeps its floor; whatever does not fit is folded into tabs.
private func expectFloors(_ board: PaneBoard) throws {
  let floor = try #require(sizing.floors[.terminal])
  for placement in board.placements {
    #expect(placement.rect.size.width >= floor.width, "\(placement.paneId)")
    #expect(placement.rect.size.height >= floor.height, "\(placement.paneId)")
  }
}

@MainActor @Test func splittingAgainAndAgainNestsSixShellsThatAllFitAWideWindow() async throws {
  let tree = try await sixShells()
  #expect(Set(tree.paneIdsInCanonicalOrder) == ["a", "n1", "n2", "n3", "n4", "n5"])
  let board = try PaneBoardPolicy.board(
    tree: tree, viewport: PaneLayoutSize(width: 2400, height: 1400), sizing: sizing)
  #expect(board.tabs == nil)
  #expect(board.placements.count == 6)
  try expectFloors(board)
}

@MainActor @Test func aWindowTooSmallForSixShellsFoldsThemIntoTabsInsteadOfBreakingTheirFloors()
  async throws
{
  let board = try PaneBoardPolicy.board(
    tree: try await sixShells(), viewport: PaneLayoutSize(width: 700, height: 500),
    sizing: sizing)
  #expect(board.paneIds.count == 6)
  try expectFloors(board)
}

@MainActor @Test func closingAShellCollapsesItsSplit() throws {
  var tree = PaneLayoutTree.leaf(PaneLayoutLeaf(paneId: "a", kind: .terminal))
  for (id, axis) in [("b", PaneLayoutAxis.horizontal), ("c", .vertical)] {
    tree = try PaneLayoutTreeMutation.splitting(
      tree, anchorPaneId: id == "b" ? "a" : "b",
      newLeaf: PaneLayoutLeaf(paneId: id, kind: .terminal),
      axis: axis)
  }
  let closed = try #require(tree.removingPane(withId: "c"))
  #expect(closed.paneIdsInCanonicalOrder == ["a", "b"])
  guard case .split(let split) = closed else {
    Issue.record("the pair stays a split")
    return
  }
  #expect(split.children.count == 2)
  guard case .leaf = split.children[1].tree else {
    Issue.record("b is a leaf again")
    return
  }
}

/// The tree of the last layout the split stored.
@MainActor private func storedTree(_ seen: Seen, _ client: EngineClient) async -> PaneLayoutTree? {
  guard let layout = await storedLayout(seen) else { return nil }
  return PaneLayoutState(
    workspaceLayout: layout["layout"], livePanes: client.layoutPanes(client.panes)
  ).tree
}
