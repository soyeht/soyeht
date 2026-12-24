import SoyehtProtocol

/// Where the person was in each workspace in this run of the app: the pane they left there, which
/// coming back to the workspace selects, and the agent pane they were last on there, which page
/// context goes to (`preferredAgentPane`). Memory only, one entry per workspace, and an entry goes
/// with its workspace or its panes. The Windows and Linux app keeps the pane left by the same rule
/// (`contracts/vectors/workspace-return.json`).
struct WorkspaceReturns {
  struct Entry {
    var paneId: String?
    var agentPaneId: String?
    var isEmpty: Bool { paneId == nil && agentPaneId == nil }
  }

  private(set) var entries: [String: Entry] = [:]

  mutating func selected(_ pane: Pane) {
    var entry = entries[pane.workspaceId] ?? Entry()
    entry.paneId = pane.paneId
    if pane.mode == .agent { entry.agentPaneId = pane.paneId }
    entries[pane.workspaceId] = entry
  }

  mutating func forget(workspaceId: String) {
    entries[workspaceId] = nil
  }

  mutating func forget(paneId: String) {
    keep { $0 != paneId }
  }

  /// Drops what a snapshot no longer lists.
  mutating func retain(workspaceIds: Set<String>, paneIds: Set<String>) {
    entries = entries.filter { workspaceIds.contains($0.key) }
    keep { paneIds.contains($0) }
  }

  private mutating func keep(_ holds: (String) -> Bool) {
    entries = entries.compactMapValues { entry in
      let kept = Entry(
        paneId: entry.paneId.flatMap { holds($0) ? $0 : nil },
        agentPaneId: entry.agentPaneId.flatMap { holds($0) ? $0 : nil })
      return kept.isEmpty ? nil : kept
    }
  }
}

extension EngineClient {
  /// The pane that going to `workspaceId` selects: the one left there while that workspace still
  /// holds it, else its first pane.
  public func paneToReturnTo(in workspaceId: String) -> Pane? {
    if let paneId = workspaceReturns.entries[workspaceId]?.paneId,
      let left = panes.first(where: { $0.paneId == paneId && $0.workspaceId == workspaceId })
    {
      return left
    }
    return panes.first { $0.workspaceId == workspaceId }
  }

  /// Goes to a workspace: the window shows it, with the pane to return to selected. A workspace
  /// with no pane leaves the selection where it is.
  public func selectWorkspace(_ workspaceId: String) {
    showWorkspace(workspaceId)
    if let pane = paneToReturnTo(in: workspaceId) { select(pane.paneId) }
  }

  /// The workspace the window is on: the one it was put on, else the selected pane's, else the
  /// first one.
  public var shownWorkspaceId: String? {
    windowWorkspaceId ?? paneOutline(of: selectedPaneId)?.workspaceId
      ?? workspaces.first?.workspaceId
  }

  /// Puts the window on a workspace of this engine and keeps the selection. One that is not listed
  /// is ignored: the window is never on an id that is gone.
  public func showWorkspace(_ workspaceId: String) {
    guard windowWorkspaceId != workspaceId,
      workspaces.contains(where: { $0.workspaceId == workspaceId })
    else { return }
    windowWorkspaceId = workspaceId
  }

  /// Takes the window off `workspaceId`, which is closing or gone, when it is on it: to the
  /// neighbour a closed tab leaves in `order`, at the pane left there, or to none. The Windows and
  /// Linux app does the same (`contracts/vectors/workspace-return.json`).
  public func leaveWorkspace(_ workspaceId: String) {
    guard shownWorkspaceId == workspaceId else { return }
    let next = WorkspaceTabStripPolicy.selectionAfterClosing(
      workspaceId: workspaceId, orderedWorkspaceIds: workspaces.map(\.workspaceId))
    if let next {
      selectWorkspace(next)
    } else {
      windowWorkspaceId = nil
      select(nil)
    }
  }

  /// Keeps the window where it is from now on, once there is a workspace to be on.
  func pinWindowWorkspace() {
    if windowWorkspaceId == nil { windowWorkspaceId = shownWorkspaceId }
  }

  /// After a snapshot: a window on a workspace that is gone moves to its nearest survivor in the
  /// order it was in before, by the rule of a close.
  func settleWindowWorkspace(previousOrder: [String]) {
    let listed = Set(workspaces.map(\.workspaceId))
    if let shown = windowWorkspaceId, !listed.contains(shown) {
      let next = WorkspaceTabStripPolicy.selectionAfterClosing(
        workspaceId: shown,
        orderedWorkspaceIds: previousOrder.filter { $0 == shown || listed.contains($0) })
      // With no survivor the snapshot's own selection stands.
      windowWorkspaceId = nil
      if let next { selectWorkspace(next) }
    }
    pinWindowWorkspace()
  }

  public func preferredAgentPane(in workspaceId: String) -> Pane? {
    if let paneId = workspaceReturns.entries[workspaceId]?.agentPaneId,
      let pane = panes.first(where: {
        $0.paneId == paneId && $0.workspaceId == workspaceId && $0.mode == .agent
      })
    {
      return pane
    }
    return panes.first { $0.workspaceId == workspaceId && $0.mode == .agent }
  }
}
