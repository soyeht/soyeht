import SoyehtClient
import SwiftUI

/// What the pane keys do to the window of the agents' place: the focus moves to the pane in a
/// direction, and the Zoom Pane command turns the zoom (ADR 0184) on or off unless a sheet is over
/// the window. A pane taking the focus, the window leaving the agents' place or its workspace
/// changing (a pane selected in another workspace too) end the zoom.
struct PaneKeysHost: ViewModifier {
  @Binding var zoom: PaneZoom
  let client: EngineClient
  let workspaceId: String?
  let viewport: CGSize
  let agentsPlace: Bool
  let sheetShown: Bool

  func body(content: Content) -> some View {
    content
      .onChange(of: client.selectedPaneId) { _, paneId in zoom.focusChanged(to: paneId) }
      .onChange(of: agentsPlace) { _, _ in zoom.leave() }
      .onChange(of: workspaceId) { _, _ in zoom.leave() }
      .onReceive(NotificationCenter.default.publisher(for: .zoomSoyehtPane)) { _ in
        guard agentsPlace, !sheetShown else { return }
        zoom.toggle(focused: client.selectedPaneId)
      }
      .onReceive(NotificationCenter.default.publisher(for: .moveSoyehtPaneFocus)) { note in
        guard agentsPlace, let move = note.object as? PaneFocusMove, let workspaceId,
          let paneId = client.paneToFocus(
            move, workspaceId: workspaceId,
            viewport: PaneLayoutSize(width: viewport.width, height: viewport.height),
            sizing: MacPaneLayoutMetrics.sizing)
        else { return }
        client.select(paneId)
      }
  }
}
