#if os(macOS)
  import AppKit

  /// The app's one rule about sheets and Quit: a sheet never prevents it.
  ///
  /// AppKit refuses Quit, without a word and without asking the application's delegate, while a
  /// window has a sheet whose `preventsApplicationTerminationWhenModal` is set, as it is by
  /// default. The rule is installed once, where the app is assembled, and holds for every sheet
  /// attached to any window, SwiftUI's and the system's alerts alike, so no sheet says anything
  /// about it.
  public enum SheetsNeverPreventQuit {
    /// Watches `center` for windows about to open a sheet, and for a sheet that ends, after which
    /// one that was waiting behind it takes its place. The observations last until they are
    /// removed from `center`; the app keeps them for as long as it runs.
    @MainActor @discardableResult
    public static func install(on center: NotificationCenter = .default) -> [any NSObjectProtocol] {
      [NSWindow.willBeginSheetNotification, NSWindow.didEndSheetNotification].map { name in
        center.addObserver(forName: name, object: nil, queue: nil) { notice in
          guard let window = notice.object as? NSWindow else { return }
          // The notice comes before the sheets change: they are read on the next turn.
          Task { @MainActor in
            for sheet in window.sheets { sheet.preventsApplicationTerminationWhenModal = false }
          }
        }
      }
    }
  }
#endif
