import SwiftUI

extension View {
  /// Escape closes this sheet, whatever in it has the keyboard; `close` is what its Cancel or Done
  /// does. A sheet is a window of its own, so the overlays' reader (`OverlayKeyboardView`) leaves
  /// its keys alone, and SwiftUI needs both halves: `onExitCommand` hears Escape only from a view
  /// that has the keyboard, and a cancel button only while none has it.
  @ViewBuilder public func closesOnEscape(_ close: @escaping () -> Void) -> some View {
    #if os(macOS)
      onExitCommand(perform: close)
        .background {
          Button("", action: close).keyboardShortcut(.cancelAction)
            .buttonStyle(.plain).frame(width: 0, height: 0).opacity(0).accessibilityHidden(true)
        }
    #else
      self
    #endif
  }
}
