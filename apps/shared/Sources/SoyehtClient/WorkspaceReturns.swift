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
