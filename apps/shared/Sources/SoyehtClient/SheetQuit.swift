import SwiftUI

extension View {
  /// For the content of a sheet of the Mac: lets the person quit the app while the sheet is up.
  /// AppKit otherwise refuses Quit, without saying anything, for as long as a window has a sheet
  /// attached (`NSWindow.preventsApplicationTerminationWhenModal`, yes by default). Nothing on a
  /// system with no Quit.
  public func letsAppQuit() -> some View {
    #if os(macOS)
      background { SheetQuitPermission().frame(width: 0, height: 0) }
    #else
      self
    #endif
  }
}

#if os(macOS)
  import AppKit

  private struct SheetQuitPermission: NSViewRepresentable {
    func makeNSView(context: Context) -> SheetQuitPermissionView { SheetQuitPermissionView() }

    func updateNSView(_ view: SheetQuitPermissionView, context: Context) { view.allow() }
  }

  /// Sets the permission on the window it is put in, which for a sheet's content is the sheet.
  private final class SheetQuitPermissionView: NSView {
    override func viewDidMoveToWindow() {
      super.viewDidMoveToWindow()
      allow()
    }

    func allow() {
      window?.preventsApplicationTerminationWhenModal = false
    }
  }
#endif
