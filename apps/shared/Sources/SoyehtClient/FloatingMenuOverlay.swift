import SwiftUI

#if os(macOS)
  import AppKit
#endif

/// When a click closes a menu drawn over its parent: a click that lands outside the menu. A
/// click inside it is the choice's own.
public enum FloatingMenuDismissal {
  public static func closes(clickAt point: CGPoint, menuFrame: CGRect) -> Bool {
    !menuFrame.contains(point)
  }
}

#if os(macOS)
  /// A floating menu drawn inside the window, over the view that carries it, where a popover is a
  /// window of its own that can run past the window's edge and be cut off. The parent places it
  /// (an `overlay` with its alignment and offset), so it stays inside the parent. A click outside
  /// it, Escape, or something that comes over the panes closes it; a click on the control that opened
  /// it reaches that control first. Opened beside the form of a new pane, it has the keys until it goes.
  public struct FloatingMenuOverlay: View {
    let choices: [FloatingMenuChoice]
    let close: () -> Void
    @State private var frame = CGRect.zero
    @State private var monitor: Any?
    @State private var window = WindowReference()
    @Environment(PaneMenuAvailability.self) private var menu: PaneMenuAvailability?

    public init(choices: [FloatingMenuChoice], close: @escaping () -> Void) {
      self.choices = choices
      self.close = close
    }

    private static let escape: UInt16 = 53

    public var body: some View {
      FloatingMenu(choices: choices)
        .onGeometryChange(for: CGRect.self) {
          $0.frame(in: .global)
        } action: {
          frame = $0
        }
        .background(HostWindowReader(reference: window))
        .onChange(of: menu?.panesTakeKeys) { _, takeKeys in if takeKeys == false { close() } }
        .onAppear(perform: start)
        .onDisappear(perform: stop)
    }

    private func start() {
      if menu?.paneMenuOpened() == false { return close() }
      let window = window
      monitor = NSEvent.addLocalMonitorForEvents(matching: [
        .leftMouseUp, .rightMouseDown, .keyDown,
      ]) { event in
        if event.type == .keyDown {
          guard event.keyCode == Self.escape,
            let source = event.window.map(ObjectIdentifier.init)
          else { return event }
          let own = MainActor.assumeIsolated {
            guard window.takesKey(of: source) else { return false }
            close()
            return true
          }
          return own ? nil : event
        }
        // A left click is read as it ends, when a button's action runs, so the control that opened
        // the menu closes it by itself. The click's point is in the window's top-left space, the
        // one `frame` is in.
        guard let height = event.window?.contentView?.bounds.height else { return event }
        let point = CGPoint(x: event.locationInWindow.x, y: height - event.locationInWindow.y)
        if FloatingMenuDismissal.closes(clickAt: point, menuFrame: frame) {
          // After the click has reached its target.
          DispatchQueue.main.async { MainActor.assumeIsolated { close() } }
        }
        return event
      }
    }

    private func stop() {
      // One that was refused never had the keys.
      guard let monitor else { return }
      NSEvent.removeMonitor(monitor)
      self.monitor = nil
      menu?.keyboard?.paneMenuClosed()
    }
  }
#endif
