import Foundation
import SoyehtProtocol

/// A key that moves the focus between the panes of a workspace, as tmux's prefix arrows do.
public enum PaneFocusMove: Equatable, Sendable {
  case toward(PaneBoardDirection)
  case next
  case previous
}

extension EngineClient {
  /// The other pane the focus moves to now, from the selected one, on the board the workspace's
  /// panes make in `viewport` (the arrangement the person sees, tabs included). Nil when the key
  /// would do nothing: the pane commands are not `enabled`, or no other pane lies that way.
  public func paneFocusTarget(
    _ move: PaneFocusMove, workspaceId: String?, viewport: PaneLayoutSize,
    sizing: PaneLayoutSizingPolicy, enabled: Bool
  ) -> String? {
    guard enabled, let workspaceId,
      let board = paneBoard(workspaceId: workspaceId, viewport: viewport, sizing: sizing)
    else { return nil }
    let target =
      switch move {
      case .toward(let direction):
        board.neighbor(of: selectedPaneId, toward: direction, shown: nil)
      case .next: board.focus(after: selectedPaneId, by: 1)
      case .previous: board.focus(after: selectedPaneId, by: -1)
      }
    return target == selectedPaneId ? nil : target
  }

  #if os(macOS)
    /// The person clicked in the pane, which selects it. The keyboard is where they clicked, so its
    /// composer does not take it back.
    public func selectByClick(_ paneId: String) {
      if selectedPaneId != paneId { _ = drafts.takeFocus(for: paneId) }
      select(paneId)
    }
  #endif

  // MARK: - Which workspace the window is on, and the pane selected there

  /// The pane that going to `workspaceId` selects: the one left there while that workspace still
  /// holds it, else the first pane it lays out.
  public func paneToReturnTo(in workspaceId: String) -> Pane? {
    if let paneId = workspaceReturns.entries[workspaceId]?.paneId,
      let left = panes.first(where: { $0.paneId == paneId && $0.workspaceId == workspaceId })
    {
      return left
    }
    // The first pane the workspace lays out: an editor tab behind the one shown stays there.
    return layoutPanes(panes.filter { $0.workspaceId == workspaceId }).first
  }

  /// Goes to a workspace: the window shows it, with the pane to return to selected, or none when
  /// it has no pane. One that is not listed is ignored.
  public func selectWorkspace(_ workspaceId: String) {
    guard workspaces.contains(where: { $0.workspaceId == workspaceId }) else { return }
    showWorkspace(workspaceId)
    select(paneToReturnTo(in: workspaceId)?.paneId)
  }

  /// Selects the pane an engine answer names, while the window is still on the workspace the
  /// request was made from (`askedFrom`). A person who has gone elsewhere is not pulled back: the
  /// pane is only kept as the one to return to in its workspace.
  func selectAnswered(_ paneId: String, in workspaceId: String?, askedFrom: String?) {
    guard let askedFrom, shownWorkspaceId != askedFrom else { return select(paneId) }
    if let workspaceId = pane(paneId)?.workspaceId ?? workspaceId {
      workspaceReturns.left(paneId, in: workspaceId)
    }
  }

  /// The selection after something the engine did, which never moves the window: `kept` while
  /// `workspaceId` still holds it, else the active editor tab when `kept` was an editor tab and
  /// another remains, else the pane to return to there, else none.
  func selection(in workspaceId: String?, keeping kept: String?) -> String? {
    guard let workspaceId else { return panes.first?.paneId }
    if panes.contains(where: { $0.paneId == kept && $0.workspaceId == workspaceId }) { return kept }
    if let kept, editorWorkspace.history[workspaceId]?.contains(kept) == true,
      let tab = activeEditorPaneId(in: workspaceId)
    {
      return tab
    }
    return paneToReturnTo(in: workspaceId)?.paneId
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
  /// order it was in before, by the rule of a close. A window on a workspace then keeps it,
  /// whatever the engine has in focus. One being placed (a first connection, or nothing it was on
  /// survives) opens on that focus, which names no pane in a workspace that has none.
  func settleWindowWorkspace(previousOrder: [String], engineFocus: ClientFocus?) {
    let listed = Set(workspaces.map(\.workspaceId))
    if let shown = windowWorkspaceId, !listed.contains(shown) {
      let next = WorkspaceTabStripPolicy.selectionAfterClosing(
        workspaceId: shown,
        orderedWorkspaceIds: previousOrder.filter { $0 == shown || listed.contains($0) })
      windowWorkspaceId = nil
      if let next { selectWorkspace(next) }
    }
    var selected = selectedPaneId
    if let shown = windowWorkspaceId {
      selected = selection(in: shown, keeping: selected)
    } else if !panes.contains(where: { $0.paneId == selected }) {
      if let focused = panes.first(where: { $0.paneId == engineFocus?.paneId }) {
        selected = focused.paneId
      } else if let focused = engineFocus?.workspaceId, listed.contains(focused) {
        windowWorkspaceId = focused
        selected = paneToReturnTo(in: focused)?.paneId
      } else {
        selected = panes.first.flatMap { paneToReturnTo(in: $0.workspaceId)?.paneId }
      }
    }
    if selected != selectedPaneId { selectedPaneId = selected }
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
