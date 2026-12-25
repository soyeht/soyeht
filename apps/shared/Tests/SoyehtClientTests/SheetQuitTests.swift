#if os(macOS)
  import AppKit
  import Testing

  @testable import SoyehtClient

  /// A window that says which sheets it shows, so that none has to be put on screen.
  private final class SheetedWindow: NSWindow {
    var presented: [NSWindow] = []
    override var sheets: [NSWindow] { presented }
  }

  @MainActor private func window<Window: NSWindow>(_: Window.Type) -> Window {
    _ = NSApplication.shared
    let window = Window(
      contentRect: NSRect(x: 0, y: 0, width: 200, height: 100),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    return window
  }

  /// Quit is refused while a sheet is up unless the sheet's window says otherwise, and AppKit's
  /// default is that it does not: every sheet a window has when one begins or ends gets the
  /// permission.
  @MainActor @Test func aSheetNeverPreventsQuit() async {
    let center = NotificationCenter()
    let observations = SheetsNeverPreventQuit.install(on: center)
    defer { for observation in observations { center.removeObserver(observation) } }
    let parent = window(SheetedWindow.self)
    let sheet = window(NSWindow.self)
    let queued = window(NSWindow.self)
    defer { for each in [parent, sheet, queued] { each.close() } }
    #expect(sheet.preventsApplicationTerminationWhenModal)

    // As AppKit does it: the notice first, then the sheets change.
    center.post(name: NSWindow.willBeginSheetNotification, object: parent)
    parent.presented = [sheet]
    await settle { !sheet.preventsApplicationTerminationWhenModal }
    #expect(!sheet.preventsApplicationTerminationWhenModal)

    center.post(name: NSWindow.didEndSheetNotification, object: parent)
    parent.presented = [queued]
    await settle { !queued.preventsApplicationTerminationWhenModal }
    #expect(!queued.preventsApplicationTerminationWhenModal)
    // The window that opens them is not a sheet: nothing is said about it.
    #expect(parent.preventsApplicationTerminationWhenModal)
  }

  @MainActor @Test func noSheetLeftEndsTheWaitForOneThatNeverSaidItWent() async {
    let center = NotificationCenter()
    let turns = QuestionTurns()
    let parent = window(SheetedWindow.self)
    let sheet = window(NSWindow.self)
    defer { for each in [parent, sheet] { each.close() } }
    let observations = SheetsNeverPreventQuit.install(on: center, turns: turns) { [parent] }
    defer { for observation in observations { center.removeObserver(observation) } }
    let kept = QuestionTurns.Sheet(in: turns)
    kept.appeared(showing: nil)
    let failure = QuestionPresentation.problem("It could not be removed.")

    parent.presented = [sheet]
    center.post(name: NSWindow.didEndSheetNotification, object: parent)
    await settle { !sheet.preventsApplicationTerminationWhenModal }
    #expect(turns.turn(of: failure) == nil, "a sheet is still up")

    parent.presented = []
    center.post(name: NSWindow.didEndSheetNotification, object: parent)
    await settle { turns.turn(of: failure) != nil }
    #expect(turns.turn(of: failure) == failure)
    withExtendedLifetime(kept) {}
  }

  /// A window that says it is another's sheet, without being put on screen.
  private final class AttachedWindow: NSWindow {
    var above: NSWindow?
    override var sheetParent: NSWindow? { above }
  }

  /// SwiftUI may write the setting back when it applies a sheet or an alert anew, and before macOS
  /// 15.4 it cannot be told not to: each update of a sheet lets it through again.
  @MainActor @Test func aSheetThatIsAppliedAnewIsLetThroughOnItsNextUpdate() {
    let center = NotificationCenter()
    let observations = SheetsNeverPreventQuit.install(on: center)
    defer { for observation in observations { center.removeObserver(observation) } }
    let parent = window(NSWindow.self)
    let sheet = window(AttachedWindow.self)
    defer { for each in [parent, sheet] { each.close() } }
    sheet.above = parent

    for _ in 1...2 {
      sheet.preventsApplicationTerminationWhenModal = true
      center.post(name: NSWindow.didUpdateNotification, object: sheet)
      #expect(!sheet.preventsApplicationTerminationWhenModal)
    }
    // A window that is nobody's sheet is left as it is.
    center.post(name: NSWindow.didUpdateNotification, object: parent)
    #expect(parent.preventsApplicationTerminationWhenModal)
  }

  /// The Mac app's sources are in no test package: that the app installs the rule is held by the
  /// file that assembles it.
  @Test func theMacAppInstallsTheQuitRule() throws {
    let apps = URL(fileURLWithPath: #filePath)
      .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
      .deletingLastPathComponent()
    let text = try String(
      contentsOf: apps.appendingPathComponent("mac/Sources/SoyehtMacApp.swift"), encoding: .utf8)
    #expect(text.contains("SheetsNeverPreventQuit.install()"))
  }
#endif
