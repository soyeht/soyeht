#if os(macOS)
  import AppKit
  import SoyehtTheme
  import SwiftUI

  /// The palette's selection and caret in every plain text field of the Mac app. A window edits
  /// all its fields with one text view of its own, the field editor, which draws the system's
  /// blue unless it is told otherwise, and SwiftUI gives a field no way to tell it. So it is told
  /// here, once, each time its selection changes: that happens as a field takes the keyboard.
  public enum FieldEditorSelection {
    /// Watches `center`, where AppKit posts the change. The observation lasts until it is removed
    /// from it; the app keeps it for as long as it runs.
    @MainActor @discardableResult
    public static func install(on center: NotificationCenter = .default) -> any NSObjectProtocol {
      center.addObserver(
        forName: NSTextView.didChangeSelectionNotification, object: nil, queue: nil
      ) { notice in
        guard let editor = notice.object as? NSTextView else { return }
        // AppKit posts a text view's selection on the main thread.
        MainActor.assumeIsolated {
          guard editor.isFieldEditor else { return }
          editor.selectedTextAttributes = [
            .backgroundColor: NSColor(SoyehtThemeColors.selection)
          ]
          editor.insertionPointColor = NSColor(SoyehtThemeColors.accent)
        }
      }
    }
  }
#endif
