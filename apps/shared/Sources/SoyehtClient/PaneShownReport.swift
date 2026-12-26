import SwiftUI

/// Tells the client that a view shows a pane, for as long as it does: what the person had not read
/// there is read (contract 24, section 2), and an agent pane follows its conversation in full.
///
/// A view that stays mounted while it is hidden (in a tab nobody has open) says so with `isVisible`.
/// It reports when it appears, goes, is hidden or shown, and never for what the pane draws.
public struct PaneShownReport: ViewModifier {
  private let client: EngineClient
  private let paneId: String
  private let isVisible: Bool
  @State private var viewer = AgentPaneViewer()

  public init(client: EngineClient, paneId: String, isVisible: Bool) {
    self.client = client
    self.paneId = paneId
    self.isVisible = isVisible
  }

  public func body(content: Content) -> some View {
    content
      .onChange(of: isVisible, initial: true) { _, shown in
        client.agentPaneShown(viewer, paneId, shown)
      }
      .onChange(of: paneId) { old, new in
        client.agentPaneShown(viewer, old, false)
        client.agentPaneShown(viewer, new, isVisible)
      }
      .onDisappear { client.agentPaneShown(viewer, paneId, false) }
  }
}
