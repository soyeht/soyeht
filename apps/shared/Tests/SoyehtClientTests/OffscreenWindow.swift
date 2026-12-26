#if os(macOS)
  import AppKit
  import SwiftUI

  /// A window that is never shown, with `view` laid out in it: a test gives it keys as AppKit would.
  @MainActor func offscreenWindow(_ view: some View, width: CGFloat, height: CGFloat) -> NSWindow {
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.titled],
      backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = NSHostingView(rootView: view)
    window.contentView?.layoutSubtreeIfNeeded()
    return window
  }
#endif
