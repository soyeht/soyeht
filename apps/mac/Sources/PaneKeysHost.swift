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
  /// Who reports to `menu`: a view that replaces this one is another.
  @State private var owner = UUID()

  func body(content: Content) -> some View {
    content
      .onChange(of: client.selectedPaneId) { _, paneId in zoom.focusChanged(to: paneId) }
      .onChange(of: facts.destination == .agents) { _, _ in zoom.leave() }
      .onChange(of: workspaceId) { _, _ in zoom.leave() }
      .onAppear { menu.report(facts, by: owner) }
      .onChange(of: facts) { _, facts in menu.report(facts, by: owner) }
      .background(PaneWindowStateReader(availability: menu, owner: owner))
      .onDisappear { menu.windowClosed(by: owner) }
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
        guard let move = note.object as? PaneFocusMove, let paneId = focusTarget(move) else {
          return
        }
        client.select(paneId)
      }
      .environment(\.paneFocusTarget, focusTarget)
  }

  /// The other pane a focus key moves to now; none while the menu items are disabled.
  private func focusTarget(_ move: PaneFocusMove) -> String? {
    guard menu.isEnabled, let workspaceId,
      let paneId = client.paneToFocus(
        move, workspaceId: workspaceId,
        viewport: PaneLayoutSize(width: viewport.width, height: viewport.height),
        sizing: MacPaneLayoutMetrics.sizing),
      paneId != client.selectedPaneId
    else { return nil }
    return paneId
  }
}

private struct PaneFocusTargetKey: EnvironmentKey {
  static let defaultValue: @MainActor @Sendable (PaneFocusMove) -> String? = { _ in nil }
}

extension EnvironmentValues {
  /// The pane a key of the Pane menu that moves the focus would select now, or nil when it would
  /// do nothing. A pane that also uses such a key asks before it lets the key go.
  var paneFocusTarget: @MainActor @Sendable (PaneFocusMove) -> String? {
    get { self[PaneFocusTargetKey.self] }
    set { self[PaneFocusTargetKey.self] = newValue }
  }
}

extension View {
  /// This view floats over the pane cards: a click on it is not one on the pane beneath.
  func coversPanes(_ name: String, when covering: Bool = true) -> some View {
    modifier(PaneCover(name: name, covering: covering))
  }
}

private struct PaneCover: ViewModifier {
  let name: String
  let covering: Bool
  @Environment(PaneMenuAvailability.self) private var menu
  @State private var frame = CGRect.null
  @State private var owner = UUID()

  func body(content: Content) -> some View {
    content
      .onGeometryChange(for: CGRect.self) {
        $0.frame(in: .global)
      } action: {
        frame = $0
      }
      .onChange(of: covering ? frame : .null, initial: true) { _, cover in
        menu.reportCover(name, frame: cover, by: owner)
      }
      .onDisappear { menu.reportCover(name, frame: .null, by: owner) }
  }
}

/// Reports what only AppKit knows of the window: a sheet, an alert or a dialog attached to it,
/// whether it is in the Dock, and since when it is the one the person works in.
private struct PaneWindowStateReader: NSViewRepresentable {
  let availability: PaneMenuAvailability
  let owner: UUID

  func makeNSView(context: Context) -> ReaderView {
    ReaderView(availability: availability, owner: owner)
  }

  func updateNSView(_ view: ReaderView, context: Context) {}

  final class ReaderView: NSView {
    private let availability: PaneMenuAvailability
    private let owner: UUID

    init(availability: PaneMenuAvailability, owner: UUID) {
      self.availability = availability
      self.owner = owner
      super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      NotificationCenter.default.removeObserver(self)
      guard let window else { return }
      let app: NSApplication = NSApp
      for (name, action, object) in [
        (NSWindow.willBeginSheetNotification, #selector(sheetBegan), window as AnyObject),
        (NSWindow.didEndSheetNotification, #selector(stateChanged), window),
        // Reads the sheet again, so that an end that was missed does not leave the menu held.
        (NSWindow.didBecomeKeyNotification, #selector(stateChanged), window),
        (NSWindow.didMiniaturizeNotification, #selector(stateChanged), window),
        (NSWindow.didDeminiaturizeNotification, #selector(stateChanged), window),
        (NSWindow.didBecomeMainNotification, #selector(useChanged), window),
        (NSWindow.didResignMainNotification, #selector(useChanged), window),
        (NSApplication.didBecomeActiveNotification, #selector(useChanged), app),
        (NSApplication.didResignActiveNotification, #selector(useChanged), app),
      ] {
        NotificationCenter.default.addObserver(self, selector: action, name: name, object: object)
      }
      // A window already worked in when this view reaches it has been so from the start.
      reportUse(at: 0)
      stateChanged()
    }

    @objc private func useChanged() { reportUse(at: ProcessInfo.processInfo.systemUptime) }

    private func reportUse(at time: TimeInterval) {
      guard let window else { return }
      availability.reportWindow(
        main: window.isMainWindow, appActive: NSApp.isActive, at: time, by: owner)
    }

    /// The window has no attached sheet yet when it says one is about to begin.
    @objc private func sheetBegan() {
      DispatchQueue.main.async { [weak self] in
        guard let self, window != nil else { return }
        availability.reportSheet(attached: true, by: owner)
      }
    }

    /// Read after the current update: the view can reach its window inside one.
    @objc private func stateChanged() {
      DispatchQueue.main.async { [weak self] in
        guard let self, let window else { return }
        availability.reportSheet(attached: window.attachedSheet != nil, by: owner)
        availability.report(minimized: window.isMiniaturized, by: owner)
      }
    }
  }
}
