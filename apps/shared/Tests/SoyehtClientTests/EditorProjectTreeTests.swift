import Foundation
import SoyehtProtocol
import Testing

@testable import SoyehtClient

private func listing(
  _ path: String, _ entries: [(String, Bool)], ignored: Set<String> = [], truncated: Bool = false
) -> ProjectTreeListResult {
  ProjectTreeListResult(
    workspaceId: "workspace-1", path: path,
    entries: entries.map { name, folder in
      ProjectEntry(
        name: name, path: EditorProjectTree.join(path, name),
        kind: folder ? .directory : .file, ignored: ignored.contains(name))
    },
    truncated: truncated)
}

/// root: src/ (lib.rs, ui/ (view.swift)), README.md
func loadedTree() -> EditorProjectTree {
  var tree = EditorProjectTree()
  tree.apply(listing("", [("src", true), ("README.md", false)]))
  tree.expand("src")
  tree.apply(listing("src", [("ui", true), ("lib.rs", false)]))
  return tree
}

private func paths(_ tree: EditorProjectTree) -> [String] { tree.rows.map(\.node.path) }

@Test func treeListsOnlyExpandedFoldersAndAsksForMissingListings() {
  var tree = EditorProjectTree()
  #expect(tree.directoriesToLoad == [""])
  tree = loadedTree()
  #expect(paths(tree) == ["src", "src/ui", "src/lib.rs", "README.md"])
  #expect(tree.rows.map(\.depth) == [0, 1, 1, 0])
  #expect(tree.directoriesToLoad.isEmpty)
  #expect(tree.watchedDirectories == ["", "src"])

  let needsListing = tree.toggle("src/ui")
  #expect(needsListing)
  #expect(tree.directoriesToLoad == ["src/ui"])
  tree.apply(listing("src/ui", [("view.swift", false)]))
  #expect(paths(tree) == ["src", "src/ui", "src/ui/view.swift", "src/lib.rs", "README.md"])

  tree.collapse("src")
  #expect(paths(tree) == ["src", "README.md"])
  // A collapsed folder is no longer watched, so reopening it lists it again
  // and restores the nested folder that was open.
  #expect(tree.watchedDirectories == [""])
  let reopened = tree.expand("src")
  #expect(reopened)
  #expect(tree.directoriesToLoad == ["src"])
  tree.apply(listing("src", [("ui", true), ("lib.rs", false)]))
  #expect(tree.directoriesToLoad == ["src/ui"])
  tree.collapse(EditorProjectTree.root)
  #expect(!tree.rows.isEmpty)
}

@Test func relistingDropsVanishedEntriesWithTheirExpansionAndSelection() {
  var tree = loadedTree()
  tree.expand("src/ui")
  tree.apply(listing("src/ui", [("view.swift", false)]))
  tree.selection = "src/ui/view.swift"

  tree.apply(listing("src", [("lib.rs", false), ("main.rs", false)]))
  #expect(paths(tree) == ["src", "src/lib.rs", "src/main.rs", "README.md"])
  #expect(tree.selection == nil)
  #expect(!tree.expanded.contains("src/ui"))
  #expect(tree.children["src/ui"] == nil)
}

@Test func relistingForgetsFolderReplacedByFile() {
  var tree = loadedTree()
  tree.selection = "src/lib.rs"
  tree.apply(listing("", [("src", false), ("README.md", false)]))
  #expect(paths(tree) == ["src", "README.md"])
  #expect(tree.selection == nil)
  #expect(!tree.expanded.contains("src"))
  #expect(tree.children["src"] == nil)
  #expect(tree.watchedDirectories == [""])
}

@Test func revealExpandsEveryAncestorAndSelectsTheFile() {
  var tree = EditorProjectTree()
  tree.apply(listing("", [("src", true)]))
  let pending = tree.reveal("src/ui/view.swift")
  #expect(pending == ["src"])
  #expect(tree.selection == "src/ui/view.swift")
  #expect(EditorProjectTree.ancestors(of: "src/ui/view.swift") == ["src/ui", "src", ""])
}

@Test func aNameIsTypedAtARowOnlyWhileTheRowIsShown() {
  var tree = loadedTree()
  tree.expand("src/ui")
  tree.apply(listing("src/ui", [("view.swift", false)]))
  #expect(tree.hasEditRow(path: "src/lib.rs", creating: false))
  #expect(tree.hasEditRow(path: "src/ui", creating: true))

  tree.apply(listing("src", [("ui", true)]))
  #expect(!tree.hasEditRow(path: "src/lib.rs", creating: false))
  tree.collapse("src")
  #expect(!tree.hasEditRow(path: "src/ui", creating: true))
  tree.apply(listing("", [("src", false)]))
  #expect(!tree.hasEditRow(path: "src", creating: true))
  #expect(tree.hasEditRow(path: "src", creating: false))

  // Nothing is shown while the folders are read again, and they say so.
  tree.forgetListings()
  #expect(tree.hasEditRow(path: EditorProjectTree.root, creating: true))
  #expect(!tree.hasEditRow(path: "src", creating: false))
  #expect(!tree.directoriesToLoad.isEmpty)
}

@Test func keyboardMovesLikeZedsProjectPanel() {
  var tree = loadedTree()
  tree.handle(.down)
  #expect(tree.selection == "src")
  tree.handle(.right)
  #expect(tree.selection == "src/ui")
  // Right on a collapsed folder expands it and asks for its listing.
  let listingNeeded = tree.handle(.right)
  #expect(listingNeeded == "src/ui")
  tree.apply(listing("src/ui", [("view.swift", false)]))
  tree.handle(.right)
  #expect(tree.selection == "src/ui/view.swift")
  tree.handle(.left)
  #expect(tree.selection == "src/ui")
  tree.handle(.left)
  #expect(!tree.expanded.contains("src/ui"))
  tree.handle(.down)
  tree.handle(.down)
  tree.handle(.down)
  #expect(tree.selection == "README.md")
  tree.handle(.down)
  #expect(tree.selection == "README.md")
  tree.handle(.first)
  #expect(tree.selection == "src")
  tree.handle(.last)
  #expect(tree.selection == "README.md")
  tree.handle(.up)
  #expect(tree.selection == "src/lib.rs")
  #expect(tree.creationDirectory == "src")
}

@Test func showingIgnoredFilesRelistsEveryExpandedFolder() {
  var tree = loadedTree()
  tree.setShowIgnored(true)
  #expect(tree.showIgnored)
  #expect(tree.rows.isEmpty)
  #expect(tree.directoriesToLoad == [""])
  tree.apply(listing("", [("build", true), ("src", true)], ignored: ["build"]))
  #expect(tree.rows.first?.node.ignored == true)
}

@Test func nodeCreationDirectoryUsesFolderOrFileParent() {
  let tree = loadedTree()
  #expect(tree.node(at: "src")?.creationDirectory == "src")
  #expect(tree.node(at: "src/lib.rs")?.creationDirectory == "src")
  #expect(tree.node(at: "README.md")?.creationDirectory == EditorProjectTree.root)
}

@MainActor @Test func editorWorkspaceStateIsPrunedOnCloseSnapshotAndPairedDisconnect() throws {
  func populate(_ replica: inout EditorWorkspaceReplica, _ workspaceId: String) {
    let tab = EditorTab(
      paneId: "p-\(workspaceId)", fileId: "f-\(workspaceId)", path: "a.swift", preview: false)
    replica.setTabs([tab], for: workspaceId)
    replica.history[workspaceId] = ["p-\(workspaceId)"]
    replica.trees[workspaceId] = loadedTree()
    replica.missingFolders.insert(workspaceId)
    replica.watched[workspaceId] = [""]
    replica.tabsConnection[workspaceId] = 1
    replica.treeConnection[workspaceId] = 1
  }

  func holdsAll(_ replica: EditorWorkspaceReplica, _ workspaceId: String) -> Bool {
    replica.tabs[workspaceId] != nil && replica.history[workspaceId] != nil
      && replica.trees[workspaceId] != nil && replica.missingFolders.contains(workspaceId)
      && replica.watched[workspaceId] != nil && replica.tabsConnection[workspaceId] != nil
      && replica.treeConnection[workspaceId] != nil && replica.tabsRevision[workspaceId] != nil
  }

  func holdsNone(_ replica: EditorWorkspaceReplica, _ workspaceId: String) -> Bool {
    replica.tabs[workspaceId] == nil && replica.history[workspaceId] == nil
      && replica.trees[workspaceId] == nil && replica.refusals[workspaceId] == nil
      && !replica.missingFolders.contains(workspaceId) && replica.watched[workspaceId] == nil
      && replica.tabsConnection[workspaceId] == nil && replica.treeConnection[workspaceId] == nil
      && replica.tabsRevision[workspaceId] == nil
  }

  let client = EngineClient(socket: "/tmp/editor-workspace-prune.sock")
  populate(&client.editorWorkspace, "open")
  populate(&client.editorWorkspace, "closed")
  client.applyWorkspaceClosed(.object(["workspaceId": .string("closed")]))
  #expect(holdsNone(client.editorWorkspace, "closed"))
  #expect(holdsAll(client.editorWorkspace, "open"))

  populate(&client.editorWorkspace, "gone")
  client.disconnect()
  client.retainSnapshot(workspaceIds: ["open"], paneIds: [])
  #expect(holdsNone(client.editorWorkspace, "gone"))
  #expect(holdsAll(client.editorWorkspace, "open"))

  let credential = DeviceCredential(
    engineId: "engine", deviceId: "device",
    address: try #require(URL(string: "ws://100.64.0.1:8291")),
    token: "token", key: Data(repeating: 0, count: 32), engineKey: Data(repeating: 1, count: 32))
  let paired = EngineClient(credential: credential)
  populate(&paired.editorWorkspace, "open")
  paired.disconnect()
  #expect(holdsNone(paired.editorWorkspace, "open"))
}

@Test func truncatedFoldersPlaceAMarkerAfterTheirLastVisibleChildAndRoot() {
  var tree = EditorProjectTree()
  tree.apply(listing("", [("src", true), ("README.md", false)], truncated: true))
  tree.expand("src")
  tree.apply(listing("src", [("ui", true), ("lib.rs", false)], truncated: true))
  tree.expand("src/ui")
  tree.apply(listing("src/ui", [("view.swift", false)]))

  let labels = tree.displayRows.map { row -> String in
    switch row {
    case .entry(let entry): "\(entry.depth):\(entry.node.path)"
    case .truncated(let directory, let depth): "\(depth):truncated(\(directory))"
    }
  }
  #expect(
    labels == [
      "0:src",
      "1:src/ui",
      "2:src/ui/view.swift",
      "1:src/lib.rs",
      "1:truncated(src)",
      "0:README.md",
      "0:truncated()",
    ])
  #expect(paths(tree) == ["src", "src/ui", "src/ui/view.swift", "src/lib.rs", "README.md"])

  tree.collapse("src")
  #expect(
    tree.displayRows.map(\.id) == ["src", "README.md", "/truncated/"])
  tree.expand("src")
  #expect(
    tree.displayRows.map(\.id) == ["src", "README.md", "/truncated/"])
}

@Test func renameTargetKeepsSpacesAndComparesUtf8Bytes() {
  #expect(EditorProjectTree.renameTarget(for: " a.txt ", to: " a.txt ") == nil)
  #expect(EditorProjectTree.renameTarget(for: "dir/ a.txt ", to: " a.txt ") == nil)
  #expect(EditorProjectTree.renameTarget(for: "dir/ a.txt ", to: "a.txt") == "dir/a.txt")
  let nfc = "dir/caf\u{00E9}.txt"
  let nfdName = "cafe\u{0301}.txt"
  #expect(EditorProjectTree.renameTarget(for: nfc, to: "caf\u{00E9}.txt") == nil)
  let renamed = EditorProjectTree.renameTarget(for: nfc, to: nfdName)
  #expect(renamed?.utf8.elementsEqual("dir/\(nfdName)".utf8) == true)
}

@MainActor @Test func missingRootFolderClearsWatchedAndMissingSubfolderStillCloses() {
  let client = EngineClient(socket: "/tmp/editor-project-missing.sock")
  client.editorWorkspace.trees["workspace-1"] = loadedTree()
  client.editorWorkspace.watched["workspace-1"] = ["", "src"]

  let missingSubfolder = ClientFailure.remote(ErrorKind.not_found.rawValue, "gone")
  client.closeUnreadDirectory("workspace-1", path: "src", missingSubfolder)
  #expect(!client.projectTree("workspace-1").expanded.contains("src"))
  #expect(client.projectTree("workspace-1").children["src"] == nil)

  let missingRoot = ClientFailure.remote(ErrorKind.workspace_folder_missing.rawValue, "missing")
  client.closeUnreadDirectory("workspace-1", path: EditorProjectTree.root, missingRoot)
  #expect(client.editorWorkspace.missingFolders.contains("workspace-1"))
  #expect(client.projectTree("workspace-1").children.isEmpty)
  #expect(client.editorWorkspace.watched["workspace-1"] == nil)
}

@MainActor @Test func lateListingForCollapsedFolderIsIgnored() {
  let client = EngineClient(socket: "/tmp/editor-project-late.sock")
  var tree = loadedTree()
  tree.expand("src/ui")
  #expect(tree.wants(EditorProjectTree.root))
  #expect(tree.wants("src"))
  #expect(tree.wants("src/ui"))
  tree.collapse("src")
  #expect(!tree.wants("src"))
  #expect(!tree.wants("src/ui"))
  client.editorWorkspace.trees["workspace-1"] = tree

  client.applyProjectListing(
    "workspace-1", listing("src", [("stale.rs", false)]), showIgnored: false)
  client.applyProjectListing(
    "workspace-1", listing("src/ui", [("stale.swift", false)]), showIgnored: false)
  #expect(client.projectTree("workspace-1").children["src"] == nil)
  #expect(client.projectTree("workspace-1").children["src/ui"] == nil)
  client.editorWorkspace.trees["workspace-1"]?.expand("src")
  #expect(client.projectTree("workspace-1").directoriesToLoad == ["src"])
}

@MainActor @Test func disconnectDuringRefreshKeepsExpandedFoldersOpen() async {
  let client = EngineClient(socket: "/tmp/editor-project-refresh.sock")
  client.editorWorkspace.trees["workspace-1"] = loadedTree()
  let completed = await client.refreshDirectories("workspace-1", paths: ["", "src"])
  #expect(!completed)
  #expect(client.projectTree("workspace-1").expanded.contains("src"))
  #expect(client.projectTree("workspace-1").children["src"] != nil)
}

private func expandedTree(folderNames: [String]) -> EditorProjectTree {
  var tree = EditorProjectTree()
  tree.apply(listing("", folderNames.map { ($0, true) }))
  for name in folderNames {
    tree.expand(name)
    tree.apply(listing(name, []))
  }
  return tree
}

@Test func watchedDirectoriesAreCappedToRootAndMostRecentlyOpened() {
  let limit = ProtocolLimits.projectTreeWatches
  let names = (0..<(limit + 2)).map { String(format: "d%03d", $0) }
  var tree = expandedTree(folderNames: names)

  let watched = tree.watchedDirectories
  #expect(watched.count == limit)
  #expect(watched.contains(EditorProjectTree.root))
  // The 3 oldest folders (d000, d001, d002) drop out; root + last (limit - 1) stay.
  #expect(!watched.contains("d000"))
  #expect(!watched.contains("d001"))
  #expect(!watched.contains("d002"))
  #expect(watched.contains("d003"))
  #expect(watched.contains(names[limit + 1]))

  // Reopening an old folder brings it back into the watched set.
  tree.collapse("d000")
  tree.expand("d000")
  tree.apply(listing("d000", []))
  #expect(tree.watchedDirectories.contains("d000"))
  #expect(!tree.watchedDirectories.contains("d003"))
}

@Test func aFolderThatWasNotWatchedIsListedAgainWhenItIs() {
  let limit = ProtocolLimits.projectTreeWatches
  let names = (0..<limit).map { String(format: "d%03d", $0) }
  var tree = expandedTree(folderNames: Array(names.dropLast()))
  #expect(tree.settleWatched(tree.watchedDirectories) == ([], false))

  // One more than the engine takes: the oldest is left out, and that is told once.
  tree = expandedTree(folderNames: names)
  #expect(tree.settleWatched(tree.watchedDirectories) == ([], true))
  #expect(tree.settleWatched(tree.watchedDirectories) == ([], false))

  tree.collapse(names[limit - 1])
  #expect(tree.settleWatched(tree.watchedDirectories) == (["d000"], false))
  #expect(tree.settleWatched(tree.watchedDirectories) == ([], false))

  tree.expand(names[limit - 1])
  tree.apply(listing(names[limit - 1], []))
  #expect(tree.settleWatched(tree.watchedDirectories) == ([], true))
}

@MainActor @Test func concurrentProjectTreeSyncSerializesWatchesAndReconcilesLatestTree()
  async throws
{
  let client = EngineClient(socket: "/tmp/editor-project-watch-sync.sock")
  client.connected = true
  client.editorWorkspace.treeConnection["workspace-1"] = client.connectionRevision
  var tree = EditorProjectTree()
  tree.apply(listing("", [("src", true), ("tests", true)]))
  client.editorWorkspace.trees["workspace-1"] = tree
  client.editorWorkspace.watched["workspace-1"] = [""]

  var watchCalls: [[String]] = []
  var holdFirstWatch = true
  var releaseWatch: CheckedContinuation<JsonValue, any Error>?
  client.requestStub = { method, params in
    if method == .projectTreeList {
      let path = params["path"].string ?? ""
      return try .encoded(listing(path, []))
    }
    if method == .projectTreeWatch {
      let paths = try params.decoded(ProjectTreeWatchParams.self).paths
      watchCalls.append(paths)
      if holdFirstWatch {
        holdFirstWatch = false
        return try await withCheckedThrowingContinuation { releaseWatch = $0 }
      }
      return .object([:])
    }
    return .object([:])
  }

  let first = Task { await client.updateProjectTree("workspace-1") { $0.expand("src") } }
  try await waitUntil { releaseWatch != nil }
  let second = Task { await client.updateProjectTree("workspace-1") { $0.expand("tests") } }
  await second.value
  #expect(watchCalls == [["", "src"]])
  releaseWatch?.resume(returning: .object([:]))
  releaseWatch = nil
  await first.value
  #expect(watchCalls == [["", "src"], ["", "src", "tests"]])
  #expect(client.editorWorkspace.watched["workspace-1"] == ["", "src", "tests"])

  holdFirstWatch = true
  let third = Task { await client.updateProjectTree("workspace-1") { $0.collapse("tests") } }
  try await waitUntil { releaseWatch != nil }
  let fourth = Task { await client.updateProjectTree("workspace-1") { $0.collapse("src") } }
  await fourth.value
  releaseWatch?.resume(returning: .object([:]))
  await third.value
  #expect(watchCalls.last == [""])
  #expect(client.editorWorkspace.watched["workspace-1"] == [""])
}
