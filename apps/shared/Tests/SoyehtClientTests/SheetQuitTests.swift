#if os(macOS)
  import AppKit
  import SwiftUI
  import Testing

  @testable import SoyehtClient

  /// A window that is never put on screen, as a sheet's content gets one.
  @MainActor private func window<Content: View>(hosting content: Content) -> NSWindow {
    _ = NSApplication.shared
    let window = NSWindow(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 100),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    let host = NSHostingView(rootView: content.frame(width: 200, height: 100))
    window.contentView = host
    host.layoutSubtreeIfNeeded()
    return window
  }

  /// Quit is refused while a sheet is up unless the sheet's window says otherwise: the default of
  /// AppKit is what trapped the person behind a sheet that would not close.
  @MainActor @Test func theContentOfASheetLetsTheAppQuit() {
    let plain = window(hosting: Color.clear)
    let allowing = window(hosting: Color.clear.letsAppQuit())
    defer {
      plain.close()
      allowing.close()
    }
    #expect(plain.preventsApplicationTerminationWhenModal)
    #expect(!allowing.preventsApplicationTerminationWhenModal)
  }

  /// The Mac app's views are in no test package: the surface every sheet of the app is drawn
  /// with, and the one sheet the shared client presents itself, are held to the rule by their
  /// sources.
  @Test func everySheetSurfaceOfTheMacLetsTheAppQuit() throws {
    let apps = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent()
    let sources = [
      "mac/Sources/MacStyle.swift", "shared/Sources/SoyehtClient/HarnessRaceSheet.swift",
    ]
    for source in sources {
      let text = try String(contentsOf: apps.appendingPathComponent(source), encoding: .utf8)
      #expect(text.contains(".letsAppQuit()"), "\(source)")
    }
  }
#endif
