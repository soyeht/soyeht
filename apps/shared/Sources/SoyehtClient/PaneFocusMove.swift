import Foundation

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
}
