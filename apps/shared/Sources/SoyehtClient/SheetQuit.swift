#if os(macOS)
  import AppKit

  /// The app's one rule about sheets and Quit: a sheet never prevents it.
  ///
  /// AppKit refuses Quit, without a word and without asking the application's delegate, while a
  /// window has a sheet whose `preventsApplicationTerminationWhenModal` is set, as it is by
  /// default. The rule is installed once, where the app is assembled, and holds for every sheet
  /// of every window, SwiftUI's and the system's alike, so no sheet says anything about it.
  public enum SheetsNeverPreventQuit {
    /// Watches `center` for windows about to open a sheet. The observation lasts until it is
    /// removed from `center`; the app keeps it for as long as it runs.
    @MainActor @discardableResult
    public static func install(on center: NotificationCenter = .default) -> any NSObjectProtocol {
      center.addObserver(forName: NSWindow.willBeginSheetNotification, object: nil, queue: nil) {
        notice in
        guard let window = notice.object as? NSWindow else { return }
        // The notice comes before the sheet is attached: its sheets are read on the next turn.
        Task { @MainActor in
          for sheet in window.sheets { sheet.preventsApplicationTerminationWhenModal = false }
        }
      }
    }
  }
#endif
