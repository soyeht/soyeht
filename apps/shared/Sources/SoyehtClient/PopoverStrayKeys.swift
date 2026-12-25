import SwiftUI

/// Which keys a popover of rows takes. The system opens one with its first row focused, so a space
/// typed without looking pressed a row nobody had moved to, closed the popover and sent the rest of
/// the words to the pane behind it. Until the person moves among the rows, a key does nothing but
/// close the popover or reach the menu bar.
struct PopoverStrayKeys {
  private var moved = false

  /// Whether the popover gets the key. `writing` while a text field of the popover has the keyboard.
  mutating func passes(keyCode: UInt16, command: Bool, writing: Bool) -> Bool {
    if [48, 123, 124, 125, 126].contains(keyCode) { moved = true }  // Tab and the arrows.
    return moved || command || writing || keyCode == 53  // Escape.
  }
}

extension View {
  /// For the content of a popover of rows: `PopoverStrayKeys`.
  @ViewBuilder public func ignoresStrayKeys() -> some View {
    #if os(macOS)
      background { StrayKeyReader().frame(width: 0, height: 0) }
    #else
      self
    #endif
  }
}

#if os(macOS)
  import AppKit

  private struct StrayKeyReader: NSViewRepresentable {
    func makeNSView(context: Context) -> StrayKeyView { StrayKeyView() }

    func updateNSView(_ view: StrayKeyView, context: Context) {}
  }

  /// Watches the keys of the window it is in, for as long as it is there.
  @MainActor final class StrayKeyView: NSView {
    private var keys = PopoverStrayKeys()
    private var monitor: Any?

    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      if let monitor { NSEvent.removeMonitor(monitor) }
      monitor = nil
      guard window != nil else { return }
      keys = PopoverStrayKeys()
      monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
        guard let self else { return event }
        return filter(event)
      }
    }

    func filter(_ event: NSEvent) -> NSEvent? {
      guard let window, event.window === window else { return event }
      let passes = keys.passes(
        keyCode: event.keyCode, command: event.modifierFlags.contains(.command),
        writing: window.firstResponder is any NSTextInputClient)
      return passes ? event : nil
    }
  }
#endif
