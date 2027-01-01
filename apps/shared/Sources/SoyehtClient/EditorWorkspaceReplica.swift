import Foundation
import SoyehtProtocol

/// Editor state that belongs to a workspace rather than to one file: the
/// engine's tab order, this client's tab activation history and the project
/// panel tree. It lives on the client so every editor pane of a workspace, on
/// the Mac or the iPad, shows the same tabs and the same expanded folders. The language
/// requests of its files and the tab their answers open are here too.
public struct EditorWorkspaceReplica: Sendable {
  public internal(set) var tabs: [String: [EditorTab]] = [:]
  public internal(set) var history: [String: [String]] = [:]
  public internal(set) var trees: [String: EditorProjectTree] = [:]
  /// The file each workspace's editor last refused to open, until another opens or a tab is
  /// chosen.
  public internal(set) var refusals: [String: EditorOpenRefusal] = [:]
  /// The workspaces whose folder the engine could not find on its last listing of the project.
  var missingFolders: Set<String> = []
  var watched: [String: [String]] = [:]
  /// The connection each workspace's tabs and watches were last loaded on;
  /// watches belong to a connection, so a new one starts them over.
  var tabsConnection: [String: UInt64] = [:]
  var treeConnection: [String: UInt64] = [:]
  /// Incremented on every tab-order change or tab close so a failed move only reverts when idle.
  var tabsRevision: [String: UInt64] = [:]

  public init() {}

  @discardableResult
  mutating func setTabs(_ next: [EditorTab], for workspaceId: String) -> UInt64 {
    tabs[workspaceId] = next
    tabsRevision[workspaceId, default: 0] &+= 1
    return tabsRevision[workspaceId, default: 0]
  }

  mutating func retainOnly(_ workspaceIds: Set<String>) {
    keep { workspaceIds.contains($0) }
  }

  mutating func forget(_ workspaceId: String) {
    keep { $0 != workspaceId }
  }

  /// Every field is by workspace: a new one is pruned here too.
  private mutating func keep(_ isKept: (String) -> Bool) {
    tabs = tabs.filter { isKept($0.key) }
    history = history.filter { isKept($0.key) }
    trees = trees.filter { isKept($0.key) }
    refusals = refusals.filter { isKept($0.key) }
    missingFolders = missingFolders.filter(isKept)
    watched = watched.filter { isKept($0.key) }
    tabsConnection = tabsConnection.filter { isKept($0.key) }
    treeConnection = treeConnection.filter { isKept($0.key) }
    tabsRevision = tabsRevision.filter { isKept($0.key) }
  }
}

extension EngineClient {
  /// Tabs of a workspace in engine order. An editor pane the engine has not
  /// listed yet (its event is still in flight) follows at the end.
  public func editorTabs(in workspaceId: String) -> [EditorTab] {
    let live = panes.filter { $0.workspaceId == workspaceId && $0.mode == .editor }
    let liveIds = Set(live.map(\.paneId))
    var tabs = editorWorkspace.tabs[workspaceId, default: []].filter {
      liveIds.contains($0.paneId)
    }
    let listed = Set(tabs.map(\.paneId))
    for pane in live where !listed.contains(pane.paneId) {
      guard let file = editorFiles.values.first(where: { $0.file.paneId == pane.paneId })?.file
      else { continue }
      tabs.append(
        EditorTab(paneId: pane.paneId, fileId: file.fileId, path: file.path, preview: false))
    }
    return tabs
  }

  /// Whether the workspace's preview tab has typed text the engine does not have. The engine closes
  /// that tab for the next preview, since it knows of no edit of it. A tab it has not listed here
  /// yet may be the preview.
  func previewHasUnsentEdits(in workspaceId: String) -> Bool {
    filesWithUnsentEdits.contains { file in
      guard file.workspaceId == workspaceId, pane(file.paneId)?.mode != .writing else {
        return false
      }
      let tab = editorWorkspace.tabs[workspaceId]?.first { $0.paneId == file.paneId }
      return tab.map { EditorTabPolicy.isPreview($0, file: file) } ?? true
    }
  }

  /// The editor pane a workspace shows in its tabbed editor surface.
  public func activeEditorPaneId(in workspaceId: String) -> String? {
    EditorTabPolicy.active(
      selected: selectedPaneId, tabs: editorTabs(in: workspaceId).map(\.paneId),
      history: editorWorkspace.history[workspaceId] ?? [])
  }

  /// The panes a grid shows for a destination. Every grid shows the editor
  /// panes as one tabbed area: only the active tab's pane is laid out.
  public func paneGridPanes<Source: PaneLayoutSource>(
    _ workspacePanes: [Source], mode: PaneMode?
  ) -> [Source] {
    layoutPanes(workspacePanes).filter { mode == nil || $0.mode == mode }
  }

  public func activateEditorTab(_ paneId: String) {
    rememberEditorTab(paneId)
    select(paneId)
  }

  /// Keeps the tab as its workspace's latest, and drops what the last refused open said.
  func rememberEditorTab(_ paneId: String) {
    if let workspaceId = panes.first(where: { $0.paneId == paneId })?.workspaceId {
      editorWorkspace.history[workspaceId] = EditorTabPolicy.recorded(
        paneId, in: editorWorkspace.history[workspaceId] ?? [])
      editorWorkspace.refusals[workspaceId] = nil
    }
  }

  /// Shows the file the next or previous key asks for. False when the editor does not take it.
  public func cycleEditorTab(
    in workspaceId: String, forward: Bool, anotherPaneTakesKey: Bool
  ) -> Bool {
    let tabs = editorTabs(in: workspaceId).map(\.paneId)
    guard
      let next = EditorTabPolicy.keyed(
        from: activeEditorPaneId(in: workspaceId), tabs: tabs, forward: forward,
        anotherPaneTakesKey: anotherPaneTakesKey)
    else { return false }
    activateEditorTab(next)
    return true
  }

  /// Loads the engine's tab order once per connection.
  public func loadEditorTabsIfNeeded(workspaceId: String) async {
    guard connected, editorWorkspace.tabsConnection[workspaceId] != connectionRevision else {
      return
    }
    let connection = connectionRevision
    editorWorkspace.tabsConnection[workspaceId] = connection
    do { try await loadEditorTabs(workspaceId: workspaceId) } catch {
      if editorWorkspace.tabsConnection[workspaceId] == connection {
        editorWorkspace.tabsConnection[workspaceId] = nil
      }
    }
  }

  public func loadEditorTabs(workspaceId: String) async throws {
    let connection = connectionRevision
    let revision = editorWorkspace.tabsRevision[workspaceId]
    let result = try await request(
      .editorTabsList, .encoded(EditorTabsListParams(workspaceId: workspaceId))
    ).decoded(EditorTabsListResult.self)
    if connectionRevision == connection,
      editorWorkspace.tabsRevision[workspaceId] == revision,
      workspaces.contains(where: { $0.workspaceId == result.workspaceId })
    {
      editorWorkspace.setTabs(result.tabs, for: result.workspaceId)
    }
  }

  /// Closes a tab. Queued keystrokes reach the engine first, and the engine
  /// saves the draft before the pane closes, so closing never drops an edit: a tab whose edits
  /// cannot reach the engine stays, unless the person answered `question` that they are lost.
  public func closeEditorTab(
    _ paneId: String, answered question: CloseConfirmation? = nil, stalled: () -> Void = {}
  ) async throws {
    guard let pane = panes.first(where: { $0.paneId == paneId }) else { return }
    if let fileId = editorFiles.values.first(where: { $0.file.paneId == paneId })?.file.fileId {
      try await settleEditorWritesBeforeClosing(fileId, answered: question)
    }
    let workspaceId = pane.workspaceId
    if activeEditorPaneId(in: workspaceId) == paneId {
      let history = editorWorkspace.history[workspaceId] ?? []
      if let next = EditorTabPolicy.successor(
        closing: paneId, tabs: editorTabs(in: workspaceId).map(\.paneId), history: history)
      {
        activateEditorTab(next)
      }
    }
    editorWorkspace.history[workspaceId]?.removeAll { $0 == paneId }
    try await closePane(paneId, stalled: stalled)
  }

  public func moveEditorTab(workspaceId: String, paneId: String, to index: Int) async throws {
    let previous = editorWorkspace.tabs[workspaceId]
    let current = editorTabs(in: workspaceId)
    let order = EditorTabPolicy.moved(current.map(\.paneId), paneId: paneId, to: index)
    let optimistic = order.compactMap { id in current.first { $0.paneId == id } }
    let revision = editorWorkspace.setTabs(optimistic, for: workspaceId)
    let expectedIds = optimistic.map(\.paneId)
    do {
      let result = try await mutation(
        .editorTabsMove,
        EditorTabsMoveParams(
          workspaceId: workspaceId, paneId: paneId, index: UInt32(max(0, index)),
          idempotencyKey: UUID().uuidString)
      ).decoded(EditorTabsListResult.self)
      if editorWorkspace.tabsRevision[workspaceId] == revision {
        editorWorkspace.setTabs(result.tabs, for: workspaceId)
      }
    } catch {
      if editorWorkspace.tabsRevision[workspaceId] == revision,
        editorTabs(in: workspaceId).map(\.paneId) == expectedIds
      {
        editorWorkspace.tabs[workspaceId] = previous
      }
      throw error
    }
  }

  /// Lets a platform surface drain the shared editor writer before it unmounts.
  public func flushEditorEdits(fileId: String) async {
    await settleEditorWrites(fileId)
  }

  func applyEditorWorkspaceEvent(_ eventName: EventName, _ params: JsonValue) throws {
    switch eventName {
    case .editorTabsUpdated:
      let event = try params.decoded(EditorTabsUpdatedEvent.self)
      editorWorkspace.setTabs(event.tabs, for: event.workspaceId)
    case .projectEntryRenamed:
      let event = try params.decoded(ProjectEntryRenamedEvent.self)
      for file in event.files { upsertEditor(file) }
    case .projectTreeChanged:
      let event = try params.decoded(ProjectTreeChangedEvent.self)
      Task { await self.refreshProjectDirectories(event.workspaceId, paths: event.paths) }
    default: break
    }
  }

  public func editorSymbols(fileId: String, revision: String) async throws -> FileSymbolsResult {
    try await request(
      .fileSymbols, .encoded(FileSymbolsParams(fileId: fileId, revision: revision))
    ).decoded(FileSymbolsResult.self)
  }

  public func editorDefinition(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileDefinitionResult {
    try await request(
      .fileDefinition,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileDefinitionResult.self)
  }

  public func editorReferences(
    fileId: String, revision: String, position: TextPosition
  ) async throws -> FileReferencesResult {
    try await request(
      .fileReferences,
      .encoded(FilePositionParams(fileId: fileId, revision: revision, position: position))
    ).decoded(FileReferencesResult.self)
  }

  public func languageServerStatus(
    workspaceId: String? = nil, language: EditorLanguage? = nil
  ) async throws -> LspStatusResult {
    try await request(
      .lspStatus, .encoded(LspStatusParams(workspaceId: workspaceId, language: language))
    ).decoded(LspStatusResult.self)
  }

  @discardableResult
  public func openEditorLocation(_ location: FileLocation) async throws -> FileOpenResult {
    try await openEditorFile(
      workspaceId: location.workspaceId, path: location.path, line: location.range.start.line,
      column: location.range.start.column)
  }
}
