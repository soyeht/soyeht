import AppKit
import SoyehtClient
import SwiftUI

/// What the pane commands do to the window: split, open and close a pane, move the focus to the
/// pane in a direction, and turn the zoom (ADR 0184) on or off. All of them act only while
/// `PaneMenuAvailability` says so, which this also reports the window's facts to. A pane taking
/// the focus, the window leaving the agents' place or its workspace changing (a pane selected in
/// another workspace too) end the zoom.
struct PaneKeysHost: ViewModifier {
  @Binding var zoom: PaneZoom
  let client: EngineClient
  let workspaceId: String?
  let viewport: CGSize
  let facts: PaneWindowFacts
  let onNew: () -> Void
  let onSplit: (String, PaneSplitAxis) -> Void
  let onClose: (String) -> Void
  @Environment(PaneMenuAvailability.self) private var menu

  func body(content: Content) -> some View {
    content
      .onChange(of: client.selectedPaneId) { _, paneId in zoom.focusChanged(to: paneId) }
      .onChange(of: facts.destination == .agents) { _, _ in zoom.leave() }
      .onChange(of: workspaceId) { _, _ in zoom.leave() }
      .onAppear { menu.report(facts) }
      .onChange(of: facts) { _, facts in menu.report(facts) }
      .background(PaneWindowStateReader(availability: menu))
      .onDisappear { menu.windowClosed() }
      .onReceive(NotificationCenter.default.publisher(for: .newSoyehtPane)) { _ in
        guard menu.isEnabled else { return }
        onNew()
      }
      .onReceive(NotificationCenter.default.publisher(for: .splitSoyehtPane)) { note in
        guard menu.isEnabled, let axis = note.object as? PaneSplitAxis,
          let paneId = client.selectedPaneId
        else { return }
        onSplit(paneId, axis)
      }
      .onReceive(NotificationCenter.default.publisher(for: .closeSoyehtPane)) { _ in
        guard menu.isEnabled, let paneId = client.selectedPaneId else { return }
        onClose(paneId)
      }
      .onReceive(NotificationCenter.default.publisher(for: .zoomSoyehtPane)) { _ in
        guard menu.isEnabled else { return }
        zoom.toggle(focused: client.selectedPaneId)
      }
      .onReceive(NotificationCenter.default.publisher(for: .moveSoyehtPaneFocus)) { note in
        guard menu.isEnabled, let move = note.object as? PaneFocusMove, let workspaceId,
          let paneId = client.paneToFocus(
            move, workspaceId: workspaceId,
            viewport: PaneLayoutSize(width: viewport.width, height: viewport.height),
            sizing: MacPaneLayoutMetrics.sizing)
        else { return }
        client.select(paneId)
      }
  }
}

/// Reports what only AppKit knows of the window: a sheet, an alert or a dialog attached to it,
/// and whether it is in the Dock.
private struct PaneWindowStateReader: NSViewRepresentable {
  let availability: PaneMenuAvailability

  func makeNSView(context: Context) -> ReaderView { ReaderView(availability: availability) }

  func updateNSView(_ view: ReaderView, context: Context) {}

  final class ReaderView: NSView {
    private let availability: PaneMenuAvailability

    init(availability: PaneMenuAvailability) {
      self.availability = availability
      super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      NotificationCenter.default.removeObserver(self)
      guard let window else { return }
      for (name, action) in [
        (NSWindow.willBeginSheetNotification, #selector(sheetBegan)),
        (NSWindow.didEndSheetNotification, #selector(stateChanged)),
        (NSWindow.didMiniaturizeNotification, #selector(stateChanged)),
        (NSWindow.didDeminiaturizeNotification, #selector(stateChanged)),
      ] {
        NotificationCenter.default.addObserver(self, selector: action, name: name, object: window)
      }
      stateChanged()
    }

    /// The window has no attached sheet yet when it says one is about to begin.
    @objc private func sheetBegan() {
      DispatchQueue.main.async { [availability] in availability.reportSheet(attached: true) }
    }

    /// Read after the current update: the view can reach its window inside one.
    @objc private func stateChanged() {
      DispatchQueue.main.async { [weak self] in
        guard let self, let window else { return }
        availability.reportSheet(attached: window.attachedSheet != nil)
        availability.report(minimized: window.isMiniaturized)
      }
    }
  }
}
