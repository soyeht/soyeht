import Foundation
import SoyehtProtocol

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
      editorWorkspace.treeConnection[workspaceId] = connectionRevision
      editorWorkspace.watched[workspaceId] = nil
      await refreshProjectDirectories(
        workspaceId, paths: projectTree(workspaceId).watchedDirectories)
    }
    while let directory = projectTree(workspaceId).directoriesToLoad.first {
      do {
        try await loadProjectDirectory(workspaceId, path: directory)
      } catch is CancellationError {
        return
      } catch {
        guard directory != EditorProjectTree.root else {
          // A workspace whose folder is gone is a state of the workspace, not an action that failed.
          if !noteMissingWorkspaceFolder(error, workspaceId: workspaceId) {
            tell(error)
          }
          return
        }
        closeUnreadDirectory(workspaceId, path: directory, error)
      }
    }
    do {
      let watched = projectTree(workspaceId).watchedDirectories
      guard editorWorkspace.watched[workspaceId] != watched else { return }
      _ = try await request(
        .projectTreeWatch,
        .encoded(ProjectTreeWatchParams(workspaceId: workspaceId, paths: watched)))
      editorWorkspace.watched[workspaceId] = watched
    } catch is CancellationError {
      return
    } catch {
      tell(error)
    }
  }

  /// Relists folders the engine reported as changed, or that this client changed.
  public func refreshProjectDirectories(_ workspaceId: String, paths: [String]) async {
    let listed = Set(projectTree(workspaceId).watchedDirectories)
    for path in paths where listed.contains(path) {
      do {
        try await loadProjectDirectory(workspaceId, path: path)
      } catch {
        if projectTree(workspaceId).watchedDirectories.contains(path) {
          closeUnreadDirectory(workspaceId, path: path, error)
        }
      }
    }
  }

  /// Takes what could not be listed out of the panel. A folder that vanished simply closes, as its
  /// parent's next listing drops it; one the engine cannot read closes and says why. With the
  /// workspace's own folder gone nothing of it is shown, and its next listing starts afresh.
  func closeUnreadDirectory(_ workspaceId: String, path: String, _ error: Error) {
    guard path != EditorProjectTree.root else {
      if noteMissingWorkspaceFolder(error, workspaceId: workspaceId) {
        editorWorkspace.trees[workspaceId]?.forgetListings()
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
    if path == EditorProjectTree.root { editorWorkspace.missingFolders.remove(workspaceId) }
    // A listing that raced a toggle of ignored files describes the old view.
    guard projectTree(workspaceId).showIgnored == showIgnored else { return }
    var tree = projectTree(workspaceId)
    tree.apply(listing)
    editorWorkspace.trees[workspaceId] = tree
  }
}
