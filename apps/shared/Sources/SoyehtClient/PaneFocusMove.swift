import Foundation
import SoyehtProtocol

/// A key that moves the focus between the panes of a workspace, as tmux's prefix arrows do.
public enum PaneFocusMove: Equatable, Sendable {
  case toward(PaneBoardDirection)
  case next
  case previous
}

extension EngineClient {
  /// The pane the focus moves to, from the selected one, on the board the workspace's panes
  /// make in `viewport` (the arrangement the person sees, tabs included). Nil when no pane
  /// lies that way, so the focus stays.
  public func paneToFocus(
    _ move: PaneFocusMove, workspaceId: String, viewport: PaneLayoutSize,
    sizing: PaneLayoutSizingPolicy
  ) -> String? {
    guard
      let board = paneBoard(workspaceId: workspaceId, viewport: viewport, sizing: sizing)
    else { return nil }
    switch move {
    case .toward(let direction):
      return board.neighbor(of: selectedPaneId, toward: direction, shown: nil)
    case .next:
      return board.focus(after: selectedPaneId, by: 1)
    case .previous:
      return board.focus(after: selectedPaneId, by: -1)
    }
  }

  // MARK: - Which workspace the window is on, and the pane selected there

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
  /// neighbour a closed tab leaves in the strip, at the pane left there, or to none. The Windows and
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

  /// The agent pane page context goes to: the one last used in the workspace, else its first.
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
