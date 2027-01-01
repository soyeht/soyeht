import Foundation
import SoyehtProtocol

private struct ProjectTreeWatchLimitNotice: LocalizedError {
  var errorDescription: String? {
    "Too many open folders; only the newest ones update automatically."
  }
}

/// Project panel operations. Every filesystem change goes through the engine,
/// which confines it to the workspace; a paired iPhone or iPad has the same
/// powers as the person at the Mac.
extension EngineClient {
  public func projectTree(_ workspaceId: String) -> EditorProjectTree {
    editorWorkspace.trees[workspaceId] ?? EditorProjectTree()
  }

  /// Changes the panel tree, then lists the folders it now shows and updates
  /// the engine's watch on them.
  public func updateProjectTree(
    _ workspaceId: String, _ change: (inout EditorProjectTree) -> Void
  ) async {
    var tree = projectTree(workspaceId)
    change(&tree)
    editorWorkspace.trees[workspaceId] = tree
    await synchronizeProjectTree(workspaceId)
  }

  /// Lists every expanded folder that has no listing and sends the watch set.
  /// On a new connection it relists what is shown and watches it again,
  /// because watches belong to a connection.
  public func synchronizeProjectTree(_ workspaceId: String) async {
    guard connected else { return }
    if editorWorkspace.treeConnection[workspaceId] != connectionRevision {
      let revision = connectionRevision
      editorWorkspace.watched[workspaceId] = nil
      guard
        await refreshDirectories(workspaceId, paths: projectTree(workspaceId).listedDirectories)
      else { return }
      guard connected, connectionRevision == revision else { return }
      editorWorkspace.treeConnection[workspaceId] = revision
    }
    while let directory = projectTree(workspaceId).directoriesToLoad.first {
      do {
        try await loadProjectDirectory(workspaceId, path: directory)
      } catch is CancellationError {
        return
      } catch ClientFailure.disconnected {
        return
      } catch {
        guard directory != EditorProjectTree.root else {
          // A workspace whose folder is gone is a state of the workspace, not an action that failed.
          if noteMissingWorkspaceFolder(error, workspaceId: workspaceId) {
            editorWorkspace.watched[workspaceId] = nil
          } else {
            tell(error)
          }
          return
        }
        closeUnreadDirectory(workspaceId, path: directory, error)
      }
    }
    await synchronizeProjectWatch(workspaceId)
  }

  /// Has the engine watch the folders that are open, one request at a time: each replaces the
  /// one before, so two at once could leave an older list.
  private func synchronizeProjectWatch(_ workspaceId: String) async {
    guard editorWorkspace.watching.insert(workspaceId).inserted else { return }
    defer { editorWorkspace.watching.remove(workspaceId) }
    while connected {
      let watched = projectTree(workspaceId).watchedDirectories
      if editorWorkspace.watched[workspaceId] != watched {
        let connection = connectionRevision
        do {
          _ = try await request(
            .projectTreeWatch,
            .encoded(ProjectTreeWatchParams(workspaceId: workspaceId, paths: watched)))
        } catch is CancellationError {
          return
        } catch {
          tell(error)
          return
        }
        guard editorWorkspace.trees[workspaceId] != nil else { return }
        // A watch belongs to its connection: the new one has none yet.
        guard connectionRevision == connection else { continue }
        editorWorkspace.watched[workspaceId] = watched
      }
      guard let settled = editorWorkspace.trees[workspaceId]?.settleWatched(watched) else { return }
      if settled.leavesOut { tell(ProjectTreeWatchLimitNotice()) }
      _ = await refreshDirectories(workspaceId, paths: settled.stale)
      if editorWorkspace.watched[workspaceId] == projectTree(workspaceId).watchedDirectories {
        return
      }
    }
  }

  /// Relists folders the engine reported as changed, or that this client changed.
  public func refreshProjectDirectories(_ workspaceId: String, paths: [String]) async {
    _ = await refreshDirectories(workspaceId, paths: paths)
  }

  /// Whether the engine answered for every folder. Without its answer the folders stay as they are.
  func refreshDirectories(_ workspaceId: String, paths: [String]) async -> Bool {
    let listed = Set(projectTree(workspaceId).listedDirectories)
    for path in paths where listed.contains(path) {
      guard projectTree(workspaceId).listedDirectories.contains(path) else { continue }
      do {
        try await loadProjectDirectory(workspaceId, path: path)
      } catch is CancellationError {
        return false
      } catch {
        guard case ClientFailure.remote = error else {
          settleUnrequested(error, kind: "project_folder", key: workspaceId)
          return false
        }
        if projectTree(workspaceId).listedDirectories.contains(path) {
          closeUnreadDirectory(workspaceId, path: path, error)
        }
      }
    }
    return true
  }

  /// Takes what could not be listed out of the panel. A folder that vanished simply closes, as its
  /// parent's next listing drops it; one the engine cannot read closes and says why. With the
  /// workspace's own folder gone nothing of it is shown, and its next listing starts afresh.
  func closeUnreadDirectory(_ workspaceId: String, path: String, _ error: Error) {
    guard path != EditorProjectTree.root else {
      if noteMissingWorkspaceFolder(error, workspaceId: workspaceId) {
        editorWorkspace.trees[workspaceId]?.forgetListings()
        editorWorkspace.watched[workspaceId] = nil
      }
      return
    }
    editorWorkspace.trees[workspaceId]?.collapse(path)
    if case ClientFailure.remote(let kind, _, _) = error, kind != ErrorKind.not_found.rawValue,
      kind != ErrorKind.workspace_folder_missing.rawValue
    {
      tell(error)
    }
  }

  @discardableResult
  public func createProjectEntry(
    workspaceId: String, path: String, kind: ProjectEntryKind
  ) async throws -> ProjectEntry {
    try await requireEngineAnswer()
    let result = try await sendEditorCommand(
      .projectEntryCreate,
      ProjectEntryCreateParams(
        workspaceId: workspaceId, path: path, kind: kind, idempotencyKey: UUID().uuidString)
    ).decoded(ProjectEntryCreateResult.self)
    await refreshProjectDirectories(
      workspaceId, paths: EditorProjectTree.ancestors(of: result.entry.path))
    await revealProjectEntry(workspaceId, path: result.entry.path)
    return result.entry
  }

  public func renameProjectEntry(workspaceId: String, from: String, to: String) async throws {
    try await requireEngineAnswer()
    let result = try await sendEditorCommand(
      .projectEntryRename,
      ProjectEntryRenameParams(
        workspaceId: workspaceId, from: from, to: to, idempotencyKey: UUID().uuidString)
    ).decoded(ProjectEntryRenameResult.self)
    for file in result.files { upsertEditor(file) }
    await refreshProjectDirectories(
      workspaceId,
      paths: [EditorProjectTree.parent(of: from), EditorProjectTree.parent(of: to)])
    await revealProjectEntry(workspaceId, path: result.to)
  }

  /// Moves an entry to the system trash. When the engine host has no trash the
  /// result is `.needs_confirmation` and nothing changed; the caller asks the
  /// person and calls again with `permanent`.
  public func deleteProjectEntry(
    workspaceId: String, path: String, permanent: Bool = false
  ) async throws -> ProjectDeleteOutcome {
    try await requireEngineAnswer()
    let target = path.split(separator: "/")
    let affected = editorFiles.values.map(\.file).filter {
      $0.workspaceId == workspaceId && $0.path.split(separator: "/").starts(with: target)
    }
    for file in affected {
      try await settleEditorWritesBeforeClosing(file.fileId, answered: nil)
    }
    let result = try await sendEditorCommand(
      .projectEntryDelete,
      ProjectEntryDeleteParams(
        workspaceId: workspaceId, path: path, permanent: permanent,
        idempotencyKey: UUID().uuidString)
    ).decoded(ProjectEntryDeleteResult.self)
    if result.outcome != .needs_confirmation {
      await refreshProjectDirectories(workspaceId, paths: [EditorProjectTree.parent(of: path)])
    }
    return result.outcome
  }

  /// Expands the folders above `path` and selects it.
  public func revealProjectEntry(_ workspaceId: String, path: String) async {
    await updateProjectTree(workspaceId) { $0.reveal(path) }
  }

  public func setProjectTreeShowsIgnored(_ workspaceId: String, _ show: Bool) async {
    await updateProjectTree(workspaceId) { $0.setShowIgnored(show) }
  }

  private func loadProjectDirectory(_ workspaceId: String, path: String) async throws {
    let showIgnored = projectTree(workspaceId).showIgnored
    let listing = try await request(
      .projectTreeList,
      .encoded(
        ProjectTreeListParams(workspaceId: workspaceId, path: path, showIgnored: showIgnored))
    ).decoded(ProjectTreeListResult.self)
    applyProjectListing(workspaceId, listing, showIgnored: showIgnored)
  }

  func applyProjectListing(
    _ workspaceId: String, _ listing: ProjectTreeListResult, showIgnored: Bool
  ) {
    if listing.path == EditorProjectTree.root {
      editorWorkspace.missingFolders.remove(workspaceId)
    }
    // A listing that raced a toggle or collapse describes a view the panel no longer shows.
    var tree = projectTree(workspaceId)
    guard tree.showIgnored == showIgnored, tree.wants(listing.path) else { return }
    tree.apply(listing)
    editorWorkspace.trees[workspaceId] = tree
  }
}
